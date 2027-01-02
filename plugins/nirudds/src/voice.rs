//! The ROMpler voice: one zone of a ROM read at a pitch, with the era's
//! interpolation and sample words, through a resonant TVF with its own
//! envelope, and a TVA (attack, decay, sustain, release). It runs at the
//! part's era rate. Nothing allocates.
use crate::era;
use crate::rom::{Rom, Zone};

/// Samples between control updates (pitch, filter, levels).
pub const CTL: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
    /// A fast fade (stolen, or a hard stop), then done.
    Kill,
    Off,
}

/// What the part tells its voices each control step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    /// Semitones added to every voice (bend, vibrato).
    pub pitch: f32,
    /// Level multiplier (tremolo, expression).
    pub amp: f32,
    /// Octaves added to the cutoff (Darkness, the part's cutoff knob).
    pub cutoff: f32,
    /// Resonance added (-1..1).
    pub reso: f32,
}

/// A note's patch: the voice's settings with the part's offsets applied.
#[derive(Clone, Copy, Debug, Default)]
pub struct Patch {
    pub a_s: f32,
    pub d_s: f32,
    pub s: f32,
    pub r_s: f32,
    pub cutoff: f32,
    pub reso: f32,
    pub fenv: f32,
    pub fdec_s: f32,
    pub fkey: f32,
    pub vel: f32,
    pub vel_f: f32,
    pub gain: f32,
    pub vib_delay_s: f32,
}

#[derive(Clone, Copy)]
pub struct Voice {
    pub stage: Stage,
    /// The key as played (note off finds it), the channel, whether a layer.
    pub key: u8,
    pub layer: bool,
    /// The ROM slot (`Engine::roms`) and the zone it plays.
    pub slot: u16,
    pub zone: Zone,
    /// The pitch it plays (semitones, fractional: transpose, tune, glide).
    pub note: f32,
    /// Glide: from `glide_from` to `note` over the part's time.
    pub glide: f32,
    pub glide_step: f32,
    pub vel: f32,
    pub patch: Patch,
    pos: f64,
    /// TVA level and its per-sample moves.
    amp: f32,
    fenv: f32,
    /// Samples since the note began (LFO fade-in).
    age: u32,
    /// The gain ramp of this control step.
    g: f32,
    gstep: f32,
    /// TVF state per channel (TPT state variable filter).
    ic1: [f32; 2],
    ic2: [f32; 2],
    /// Filter coefficients of this control step.
    fa1: f32,
    fa2: f32,
    fa3: f32,
    fk: f32,
    /// Sustain pedal holds it.
    pub held: bool,
    /// When it began (voice stealing takes the oldest).
    pub order: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            stage: Stage::Off,
            key: 0,
            layer: false,
            slot: 0,
            zone: Zone::default(),
            note: 60.0,
            glide: 0.0,
            glide_step: 0.0,
            vel: 0.8,
            patch: Patch::default(),
            pos: 0.0,
            amp: 0.0,
            fenv: 0.0,
            age: 0,
            g: 0.0,
            gstep: 0.0,
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            fa1: 0.0,
            fa2: 0.0,
            fa3: 0.0,
            fk: 2.0,
            held: false,
            order: 0,
        }
    }
}

/// Coefficients of a TPT state variable low-pass.
#[inline]
fn svf(sr: f32, hz: f32, reso: f32) -> (f32, f32, f32, f32) {
    let g = (std::f32::consts::PI * (hz / sr).clamp(1e-4, 0.45)).tan();
    let k = 2.0 - 1.96 * reso.clamp(0.0, 1.0);
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    (a1, a2, a3, k)
}

impl Voice {
    pub fn active(&self) -> bool {
        self.stage != Stage::Off
    }
    pub fn releasing(&self) -> bool {
        matches!(self.stage, Stage::Release | Stage::Kill)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        key: u8,
        layer: bool,
        slot: u16,
        zone: Zone,
        note: f32,
        vel: f32,
        patch: Patch,
        order: u64,
    ) {
        self.stage = Stage::Attack;
        self.key = key;
        self.layer = layer;
        self.slot = slot;
        self.zone = zone;
        self.note = note;
        self.glide = 0.0;
        self.glide_step = 0.0;
        self.vel = vel;
        self.patch = patch;
        self.pos = 0.0;
        self.amp = 0.0;
        self.fenv = 1.0;
        self.age = 0;
        self.g = 0.0;
        self.gstep = 0.0;
        self.ic1 = [0.0; 2];
        self.ic2 = [0.0; 2];
        self.held = false;
        self.order = order;
    }

    pub fn release(&mut self) {
        if matches!(self.stage, Stage::Attack | Stage::Decay | Stage::Sustain) {
            self.stage = Stage::Release;
        }
    }

    pub fn kill(&mut self) {
        if self.active() {
            self.stage = Stage::Kill;
        }
    }

    /// Render `out.len()` samples at rate `sr` (the era rate), adding into
    /// `l`, `r`. `rom` is the voice's ROM (None: it was taken away, the
    /// voice ends).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        rom: Option<&Rom>,
        sr: f32,
        spec: &era::EraSpec,
        m: &Mods,
        vib_cents: &[f32],
        amp_mod: &[f32],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let Some(rom) = rom else {
            self.stage = Stage::Off;
            return;
        };
        let n = l.len().min(r.len());
        let inv_sr = 1.0 / sr;
        let p = self.patch;
        let z = self.zone;
        let ch = rom.channels.max(1);
        let frames = rom.frames();
        if z.start as usize + z.len as usize > frames || z.len < 2 {
            self.stage = Stage::Off;
            return;
        }
        let base = z.start as usize;
        let len = z.len as f64;
        let (ls, le) = (z.loop_start as f64, z.loop_end as f64);
        let looped = z.looped && le > ls + 1.0;
        let pcm = &rom.pcm[..];
        let bits = spec.bits;
        let comp = spec.companded;
        let interp = spec.interp;
        // Level: velocity, the zone, the ROM's loudness match, the patch.
        let vamp = (1.0 - p.vel) + p.vel * self.vel * self.vel;
        let level = vamp * z.gain * rom.gain * p.gain;
        // Per-sample envelope rates.
        let att = inv_sr / p.a_s.max(0.0005);
        let dec = (-inv_sr / (p.d_s.max(0.001) * 0.25)).exp();
        let rel = (-inv_sr / (p.r_s.max(0.002) * 0.25)).exp();
        let kill = (-inv_sr / 0.002).exp();
        let fdec = (-inv_sr / (p.fdec_s.max(0.001) * 0.3)).exp();
        let vib_delay = (p.vib_delay_s * sr).max(1.0);
        let mut i = 0usize;
        while i < n {
            let c = (n - i).min(CTL);
            // ---- control step
            if self.glide_step != 0.0 {
                self.glide += self.glide_step * c as f32;
                if (self.glide_step < 0.0 && self.glide <= 0.0)
                    || (self.glide_step > 0.0 && self.glide >= 0.0)
                {
                    self.glide = 0.0;
                    self.glide_step = 0.0;
                }
            }
            let fade = (self.age as f32 / vib_delay).min(1.0);
            let lv = vib_cents.get(i / CTL).copied().unwrap_or(0.0);
            let am = amp_mod.get(i / CTL).copied().unwrap_or(1.0);
            let semis = self.note + self.glide + m.pitch + lv * fade * 0.01 - z.root;
            let step = (2f64).powf(semis as f64 / 12.0) * (z.rate as f64 / sr as f64);
            let key_oct = (self.note - 60.0) / 12.0 * p.fkey;
            let vel_oct = (self.vel - 0.8) * p.vel_f;
            let oct = key_oct + vel_oct + p.fenv * self.fenv + m.cutoff;
            let hz = (p.cutoff * 2f32.powf(oct)).clamp(20.0, sr * 0.45);
            let open = p.cutoff >= 19000.0 && oct >= -0.05 && hz >= sr * 0.44;
            if !open {
                let (a1, a2, a3, k) = svf(sr, hz, (p.reso + m.reso).clamp(0.0, 0.98));
                self.fa1 = a1;
                self.fa2 = a2;
                self.fa3 = a3;
                self.fk = k;
            }
            // Resonance loses level; give some back.
            let reso_gain = 1.0 + 0.5 * (p.reso + m.reso).clamp(0.0, 1.0);
            let target = level * m.amp * am / reso_gain.sqrt();
            self.gstep = (target - self.g) / c as f32;
            // ---- the samples
            for s in 0..c {
                // TVA.
                match self.stage {
                    Stage::Attack => {
                        self.amp += att;
                        if self.amp >= 1.0 {
                            self.amp = 1.0;
                            self.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => {
                        self.amp = p.s + (self.amp - p.s) * dec;
                        if (self.amp - p.s).abs() < 1e-4 {
                            self.amp = p.s;
                            self.stage = Stage::Sustain;
                        }
                    }
                    Stage::Sustain => {}
                    Stage::Release => {
                        self.amp *= rel;
                        if self.amp < 1e-4 {
                            self.stage = Stage::Off;
                        }
                    }
                    Stage::Kill => {
                        self.amp *= kill;
                        if self.amp < 1e-4 {
                            self.stage = Stage::Off;
                        }
                    }
                    Stage::Off => {}
                }
                if self.stage == Stage::Off {
                    return;
                }
                // Read the ROM.
                let ip = self.pos as usize;
                let fr = (self.pos - ip as f64) as f32;
                let at = |k: usize, c: usize| -> f32 {
                    let mut k = k;
                    if looped {
                        while k as f64 >= le {
                            k -= (le - ls) as usize;
                        }
                    } else if k >= len as usize {
                        return 0.0;
                    }
                    era::word(pcm[(base + k) * ch + c], bits, comp)
                };
                let mut out = [0.0f32; 2];
                for (cc, o) in out.iter_mut().enumerate().take(ch) {
                    *o = match interp {
                        0 => at(ip, cc),
                        1 => {
                            let a = at(ip, cc);
                            let b = at(ip + 1, cc);
                            a + (b - a) * fr
                        }
                        _ => {
                            let xm = if ip > 0 { at(ip - 1, cc) } else { at(ip, cc) };
                            let x0 = at(ip, cc);
                            let x1 = at(ip + 1, cc);
                            let x2 = at(ip + 2, cc);
                            // Catmull-Rom.
                            let c1 = 0.5 * (x1 - xm);
                            let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
                            let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
                            ((c3 * fr + c2) * fr + c1) * fr + x0
                        }
                    };
                }
                if ch == 1 {
                    out[1] = out[0];
                }
                self.pos += step;
                if looped {
                    while self.pos >= le {
                        self.pos -= le - ls;
                    }
                } else if self.pos >= len {
                    self.stage = Stage::Off;
                }
                // TVF.
                if !open {
                    for (cc, o) in out.iter_mut().enumerate() {
                        let v3 = *o - self.ic2[cc];
                        let v1 = self.fa1 * self.ic1[cc] + self.fa2 * v3;
                        let v2 = self.ic2[cc] + self.fa2 * self.ic1[cc] + self.fa3 * v3;
                        self.ic1[cc] = 2.0 * v1 - self.ic1[cc];
                        self.ic2[cc] = 2.0 * v2 - self.ic2[cc];
                        *o = v2;
                    }
                }
                self.fenv *= fdec;
                self.g += self.gstep;
                let g = self.g * self.amp;
                let pan = z.pan;
                let (pl, pr) = if pan == 0.0 {
                    (1.0, 1.0)
                } else {
                    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
                };
                l[i + s] += out[0] * g * pl;
                r[i + s] += out[1] * g * pr;
            }
            self.age = self.age.saturating_add(c as u32);
            i += c;
        }
        // Flush tiny filter states (denormals are off, this keeps a
        // released voice from ringing on at -300 dB).
        for cc in 0..2 {
            if self.ic1[cc].abs() < 1e-20 {
                self.ic1[cc] = 0.0;
            }
            if self.ic2[cc].abs() < 1e-20 {
                self.ic2[cc] = 0.0;
            }
        }
        let _ = self.fk;
    }
}
