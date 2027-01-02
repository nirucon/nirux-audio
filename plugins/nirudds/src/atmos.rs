//! The ATMOS part: a bed under the music that needs no notes. Wind, rain,
//! a cave's drips and the deep earth are the suite's ambience layers
//! (`niruaudio::engines::ambience`, as NIRUDRONE plays them); fire is its
//! own: a low roar with crackles and the odd snap of a log.
use crate::params::*;
use niruaudio::engines::ambience::{self, Ambience};

pub struct Atmos {
    sr: f32,
    amb: Box<Ambience>,
    kind: usize,
    on: bool,
    fire: Fire,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    level: f32,
}

/// Fire: brown noise through a slow low-pass (the roar), crackles
/// (Poisson clicks through a band-pass) and snaps.
struct Fire {
    rng: u32,
    brown: [f32; 2],
    roar_lp: [f32; 2],
    bp: [[f32; 2]; 2],
    crackle: f32,
    crackle_pan: f32,
    walk: f32,
    fade: f32,
}

impl Fire {
    fn new() -> Fire {
        Fire {
            rng: 0x0bad_f00d,
            brown: [0.0; 2],
            roar_lp: [0.0; 2],
            bp: [[0.0; 2]; 2],
            crackle: 0.0,
            crackle_pan: 0.0,
            walk: 0.5,
            fade: 0.0,
        }
    }
    #[inline]
    fn u(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32
    }
    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        sr: f32,
        on: bool,
        gain: f32,
        tone: f32,
        motion: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let rate_crack = (6.0 + 30.0 * motion) / sr;
        let roar_a = 1.0 - (-2.0 * std::f32::consts::PI * (120.0 + 500.0 * tone) / sr).exp();
        let fade_step = 1.0 / (1.5 * sr);
        // Band-pass around 2-4 kHz for the crackles (a resonant one-pole pair).
        let f = (1800.0 + 2600.0 * tone) / sr;
        let g = (std::f32::consts::PI * f).tan();
        let k = 1.2;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        for i in 0..l.len().min(r.len()) {
            self.fade = if on {
                (self.fade + fade_step).min(1.0)
            } else {
                (self.fade - fade_step).max(0.0)
            };
            if self.fade <= 0.0 {
                continue;
            }
            self.walk += (self.u() - 0.5) * 0.0004;
            self.walk = self.walk.clamp(0.2, 1.0);
            let mut out = [0.0f32; 2];
            for c in 0..2 {
                let w = self.u() * 2.0 - 1.0;
                self.brown[c] = (self.brown[c] + w * 0.02) * 0.998;
                self.roar_lp[c] += roar_a * (self.brown[c] - self.roar_lp[c]);
                out[c] = self.roar_lp[c] * 2.5 * self.walk;
            }
            if self.u() < rate_crack {
                self.crackle = (0.3 + 0.7 * self.u()) * if self.u() < 0.05 { 3.0 } else { 1.0 };
                self.crackle_pan = self.u() * 2.0 - 1.0;
            }
            if self.crackle > 1e-4 {
                let x = (self.u() * 2.0 - 1.0) * self.crackle;
                self.crackle *= 0.985;
                for (c, o) in out.iter_mut().enumerate() {
                    let pan = if c == 0 {
                        1.0 - self.crackle_pan
                    } else {
                        1.0 + self.crackle_pan
                    };
                    let s = &mut self.bp[c];
                    let v3 = x - s[1];
                    let v1 = a1 * s[0] + a2 * v3;
                    let v2 = s[1] + a2 * s[0] + a3 * v3;
                    s[0] = 2.0 * v1 - s[0];
                    s[1] = 2.0 * v2 - s[1];
                    *o += v1 * 0.5 * pan;
                }
            }
            l[i] += out[0] * self.fade * gain;
            r[i] += out[1] * self.fade * gain;
        }
    }
    fn idle(&self) -> bool {
        self.fade <= 0.0
    }
}

/// ATMOS kinds to the ambience layers (`None`: fire or off).
fn layer_of(kind: usize) -> Option<usize> {
    match kind {
        1 => Some(ambience::IRON_WIND),
        3 => Some(ambience::TIN_RAIN),
        4 => Some(ambience::CAVE_DRIP),
        5 => Some(ambience::DEEP_EARTH),
        _ => None,
    }
}

impl Atmos {
    pub fn new(sr: f32, max_block: usize) -> Atmos {
        let mut amb = Box::new(Ambience::new(sr));
        amb.reset(0x44d5);
        Atmos {
            sr,
            amb,
            kind: 0,
            on: false,
            fire: Fire::new(),
            l: vec![0.0; max_block.max(64)],
            r: vec![0.0; max_block.max(64)],
            level: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.amb.reset(0x44d5);
        self.kind = 0;
        self.on = false;
        self.fire = Fire::new();
    }

    pub fn idle(&self) -> bool {
        !self.on && self.amb.idle() && self.fire.idle()
    }

    /// Render `n` samples into `self.l`, `self.r`.
    pub fn render(&mut self, v: &[f32], n: usize) {
        let n = n.min(self.l.len());
        self.l[..n].fill(0.0);
        self.r[..n].fill(0.0);
        let kind = (v[ATMOS_KIND] as usize).min(ATMOS_KINDS.len() - 1);
        let tone = v[ATMOS_TONE] * 0.01;
        let motion = v[ATMOS_MOTION] * 0.01;
        if kind != self.kind {
            // The old layer fades out (its release), the new one swells in.
            if let Some(_old) = layer_of(self.kind) {
                self.amb.note_off(40);
            }
            self.kind = kind;
            self.on = false;
        }
        let want = kind != 0;
        if let Some(layer) = layer_of(kind) {
            self.amb.set(layer, tone, motion, 2.0, 2.5);
            if want && !self.on {
                self.amb.note_on(40, 0.8);
                self.on = true;
            }
        } else {
            self.on = want;
        }
        let db = v[ATMOS_LEVEL];
        self.level = 10f32.powf(db / 20.0);
        if !self.amb.idle() {
            self.amb
                .render(self.level, &mut self.l[..n], &mut self.r[..n]);
        }
        let fire_on = kind == 2;
        if fire_on || !self.fire.idle() {
            self.fire.render(
                self.sr,
                fire_on,
                self.level,
                tone,
                motion,
                &mut self.l[..n],
                &mut self.r[..n],
            );
        }
    }
}
