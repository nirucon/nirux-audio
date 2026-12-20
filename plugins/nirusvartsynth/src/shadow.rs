//! SHADOW: a dense, dark field of noise (brown and pink, lowpassed,
//! breathing, faintly tuned to the root's chord) with every sounding
//! note carved out of it: a notch at each note and its first overtones,
//! so a chord is heard as holes in the darkness. Notches move with the
//! notes (glide, bend) and fade in and out, never switch.
use crate::dsp::{coef, Drift, Hp2, Noise, Svf};

/// Notch slots per channel.
pub const SLOTS: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// Who asked for it (voice id * 4 + harmonic); 0 is free.
    id: u32,
    hz: f32,
    target_hz: f32,
    depth: f32,
    target: f32,
    f: [Svf; 2],
}

pub struct Shadow {
    sr: f32,
    noise: [Noise; 2],
    brown: [f32; 2],
    pink: [[f32; 3]; 2],
    tone: [Svf; 2],
    tuned: [Svf; 3],
    hp: [Hp2; 2],
    slots: [Slot; SLOTS],
    breath: Drift,
    sway: Drift,
    /// How present the field is (follows the instrument's activity).
    pub presence: f32,
    q: f32,
    breath_now: f32,
    seed: u32,
}

impl Shadow {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mut hp = [Hp2::default(); 2];
        for h in hp.iter_mut() {
            h.set(sr, 40.0);
        }
        Shadow {
            sr,
            noise: [Noise::new(seed ^ 0x5bd1e995), Noise::new(seed ^ 0x1b873593)],
            brown: [0.0; 2],
            pink: [[0.0; 3]; 2],
            tone: [Svf::default(); 2],
            tuned: [Svf::default(); 3],
            hp,
            slots: [Slot::default(); SLOTS],
            breath: Drift::new(seed ^ 77),
            sway: Drift::new(seed ^ 91),
            presence: 0.0,
            q: 6.0,
            breath_now: 1.0,
            seed,
        }
    }

    pub fn reset(&mut self) {
        let sr = self.sr;
        let seed = self.seed;
        *self = Shadow::new(sr, seed);
    }

    /// The notches wanted now: (id, Hz, depth 0..1), most important first.
    /// Called every control step.
    #[allow(clippy::too_many_arguments)]
    pub fn control(
        &mut self,
        dt: f32,
        want: &[(u32, f32, f32)],
        tone_hz: f32,
        carve: f32,
        motion: f32,
        root_hz: f32,
        third: f32,
        fifth: f32,
    ) {
        let sr = self.sr;
        // Free the slots nobody wants and fade them.
        for s in self.slots.iter_mut() {
            if s.id == 0 {
                continue;
            }
            match want.iter().find(|w| w.0 == s.id) {
                Some(w) => {
                    s.target_hz = w.1;
                    s.target = w.2;
                }
                None => {
                    s.target = 0.0;
                    if s.depth < 0.002 {
                        s.id = 0;
                    }
                }
            }
        }
        for w in want.iter().take(SLOTS) {
            if self.slots.iter().any(|s| s.id == w.0) {
                continue;
            }
            if let Some(s) = self.slots.iter_mut().find(|s| s.id == 0) {
                s.id = w.0;
                s.hz = w.1;
                s.target_hz = w.1;
                s.depth = 0.0;
                s.target = w.2;
                s.f = [Svf::default(); 2];
            }
        }
        // The width of the holes: deeper carving is wider and deeper.
        self.q = 4.5 - 3.0 * carve;
        let a_hz = (dt / 0.02).min(1.0);
        let a_d = (dt / 0.06).min(1.0);
        for s in self.slots.iter_mut().filter(|s| s.id != 0) {
            s.hz *= (s.target_hz / s.hz.max(1.0)).powf(a_hz);
            s.depth += (s.target - s.depth) * a_d;
            for f in s.f.iter_mut() {
                f.set(sr, s.hz, self.q);
            }
        }
        // The field itself: its tone breathes and sways.
        let b = self.breath.step(dt, 0.08 + 0.3 * motion);
        let sw = self.sway.step(dt, 0.05 + 0.15 * motion);
        let t = tone_hz * (1.0 + 0.35 * motion * sw).max(0.3);
        for f in self.tone.iter_mut() {
            f.set(sr, t, 0.9 + 0.6 * motion * (0.5 + 0.5 * b));
        }
        self.tuned[0].set(sr, root_hz, 14.0);
        self.tuned[1].set(sr, root_hz * third, 14.0);
        self.tuned[2].set(sr, root_hz * fifth, 14.0);
        self.breath_now = 1.0 - 0.45 * motion * (0.5 + 0.5 * b);
    }

    /// Render `n` samples of the field, `level` (with the presence ramp)
    /// added into `ol`/`or`.
    /// `sounding` 0..1: how much the voices sound now (the field follows
    /// them: it rises in 0.4 s and falls in 2.5 s).
    pub fn render(&mut self, level: f32, sounding: f32, ol: &mut [f32], or: &mut [f32]) {
        let active = sounding > 0.0;
        let pres_target = sounding.min(1.0);
        let pc = coef(
            self.sr,
            if pres_target > self.presence {
                0.4
            } else {
                2.5
            },
        );
        for i in 0..ol.len() {
            self.presence += (pres_target - self.presence) * pc;
            if self.presence < 1e-5 && !active {
                continue;
            }
            let g = level * self.presence * self.breath_now;
            let mut ys = [0.0f32; 2];
            let mut tsum = 0.0;
            for c in 0..2 {
                let w = self.noise[c].next();
                // Brown and pink.
                self.brown[c] = 0.997 * self.brown[c] + 0.06 * w;
                let p = &mut self.pink[c];
                p[0] = 0.99886 * p[0] + w * 0.0555179;
                p[1] = 0.99332 * p[1] + w * 0.0750759;
                p[2] = 0.969 * p[2] + w * 0.153852;
                let pink = (p[0] + p[1] + p[2] + w * 0.1) * 0.6;
                let x = 0.8 * self.brown[c] + 0.5 * pink;
                let (lo, _) = self.tone[c].tick(x);
                ys[c] = lo;
                tsum += lo;
            }
            // Faintly tuned: the field leans to the root's chord.
            let mut tuned = 0.0;
            for f in self.tuned.iter_mut() {
                let (_, band) = f.tick(tsum * 0.5);
                tuned += band * f.k;
            }
            for c in 0..2 {
                let mut y = ys[c] + 0.6 * tuned;
                // The holes.
                for s in self.slots.iter_mut() {
                    if s.id == 0 && s.depth < 1e-4 {
                        continue;
                    }
                    let (_, band) = s.f[c].tick(y);
                    y -= s.depth * s.f[c].k * band;
                }
                ys[c] = self.hp[c].tick(y);
            }
            ol[i] += ys[0] * g;
            or[i] += ys[1] * g;
        }
    }

    /// The holes for the screen: (Hz, depth).
    pub fn holes(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.slots
            .iter()
            .filter(|s| s.id != 0 || s.depth > 0.01)
            .map(|s| (s.hz, s.depth))
    }
}
