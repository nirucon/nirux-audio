//! One voice: three oscillators and noise (an `OscSet`, one per note or per
//! unison copy) into the mixer, the ladder filter at twice the sample rate
//! (oversampled only below 80 kHz), the two contours and the amplifier (a
//! `Channel`). In paraphonic mode one channel filters several sets.
use crate::dsp::*;
use niruaudio::dsp::oversample::HalfBand;

/// Physical voices (channels and oscillator sets).
pub const POOL: usize = 8;
/// The longest control slice in samples.
pub const SLICE: usize = 16;

/// The oscillators of one note.
#[derive(Clone, Copy, Debug)]
pub struct OscSet {
    pub active: bool,
    pub key: u8,
    /// The sounding pitch (MIDI note, glides towards `target`).
    pub pitch: f32,
    pub target: f32,
    /// Unison offset in semitones and stereo position (-1..1).
    pub detune: f32,
    pub pan: f32,
    pub phase: [f32; 3],
    /// The paraphonic per-note gate (0..1) and where it is heading.
    pub gate: f32,
    pub gate_on: bool,
    /// Paraphonic: the key is still down.
    pub held: bool,
    pub age: u64,
    drift: [Drift; 4],
    /// Fixed calibration error of this voice (osc 1..3 cents, filter).
    offs: [f32; 4],
    noise: NoiseGen,
    /// Smoothed noise for the Noise modulation source.
    noise_mod: f32,
    /// The last osc 3 output, the Osc 3 modulation source.
    pub osc3: f32,
}

impl OscSet {
    pub fn new(i: usize) -> Self {
        let s = i as u32 * 7919 + 17;
        OscSet {
            active: false,
            key: 60,
            pitch: 60.0,
            target: 60.0,
            detune: 0.0,
            pan: 0.0,
            phase: [0.0, 0.31 + 0.07 * i as f32, 0.62 + 0.05 * i as f32],
            gate: 0.0,
            gate_on: false,
            held: false,
            age: 0,
            drift: [
                Drift::new(s),
                Drift::new(s + 1),
                Drift::new(s + 2),
                Drift::new(s + 3),
            ],
            offs: [hash(s + 11), hash(s + 12), hash(s + 13), hash(s + 14)],
            noise: NoiseGen::new(s * 31 + 5),
            noise_mod: 0.0,
            osc3: 0.0,
        }
    }
}

/// Settings for one slice, the same for every voice.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub sr: f32,
    /// Oversampling factor (1 or 2) and the rate the filter runs at.
    pub os: usize,
    pub fs_os: f32,
    pub wave: [usize; 3],
    /// Octave and tune offsets per oscillator (semitones).
    pub offset: [f32; 3],
    pub level: [f32; 3],
    pub noise: f32,
    pub pink: bool,
    pub o3_low: bool,
    pub o3_kbd: bool,
    pub feedback: f32,
    pub bend: f32,
    /// log2 of the cutoff knob.
    pub cutoff_log: f32,
    pub k: f32,
    pub comp: f32,
    pub two_pole: bool,
    pub contour_oct: f32,
    pub key_track: f32,
    pub drive_in: f32,
    pub drive_out: f32,
    pub fenv: ContourCoefs,
    pub aenv: ContourCoefs,
    pub vel_amp: f32,
    pub vel_filter: f32,
    /// 0 LFO, 1 osc 3, 2 noise.
    pub mod_src: usize,
    /// Modulation depths after the wheel: semitones, octaves, width, amount.
    pub m_pitch: f32,
    pub m_filter: f32,
    pub m_pw: f32,
    pub m_amp: f32,
    pub sweep_oct: f32,
    pub sweep_amp: f32,
    /// A second ladder for the right channel (the sweep's stereo phase).
    pub stereo: bool,
    pub vintage: f32,
    /// 1 / sqrt(unison count): a stack is as loud as one voice.
    pub unison_gain: f32,
    /// Glide coefficient per slice sample count (1 = no glide).
    pub glide_a: f32,
}

/// Values shared by all voices for each sample of a slice.
#[derive(Clone, Copy, Debug)]
pub struct Mods {
    pub lfo: [f32; SLICE],
    /// Sweep values (bipolar) and amp gains, left and right.
    pub sweep: [[f32; SLICE]; 2],
    pub gain: [[f32; SLICE]; 2],
}

impl Default for Mods {
    fn default() -> Self {
        Mods {
            lfo: [0.0; SLICE],
            sweep: [[0.0; SLICE]; 2],
            gain: [[1.0; SLICE]; 2],
        }
    }
}

/// A filter and amplifier path.
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    pub active: bool,
    pub key: u8,
    pub velocity: f32,
    pub released: bool,
    pub age: u64,
    pub fenv: Contour,
    pub aenv: Contour,
    ladder: [Ladder; 2],
    down: [HalfBand; 2],
    fb: f32,
    exc: Rng,
    /// A tick into the ladder at the note start, so a self-oscillating
    /// filter rings at once (an analog gate's click does the same).
    ping: f32,
    /// The last cutoff (log2 Hz) for the display.
    pub cutoff_now: f32,
}

impl Channel {
    pub fn new(i: usize) -> Self {
        Channel {
            active: false,
            key: 60,
            velocity: 0.8,
            released: true,
            age: 0,
            fenv: Contour::default(),
            aenv: Contour::default(),
            ladder: [Ladder::default(); 2],
            down: [HalfBand::new(10, 0.04); 2],
            fb: 0.0,
            exc: Rng(0x1234_5677 + i as u32 * 977),
            ping: 0.0,
            cutoff_now: 10.0,
        }
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.released = true;
        self.fenv = Contour::default();
        self.aenv = Contour::default();
        for l in self.ladder.iter_mut() {
            l.reset();
        }
        for d in self.down.iter_mut() {
            d.reset();
        }
        self.fb = 0.0;
    }

    pub fn trigger(&mut self) {
        self.fenv.gate_on();
        self.aenv.gate_on();
        self.released = false;
        self.active = true;
        self.ping = 1.0;
    }

    pub fn release(&mut self) {
        self.fenv.gate_off();
        self.aenv.gate_off();
        self.released = true;
    }

    /// The loudness now (for stealing and the display).
    pub fn level(&self) -> f32 {
        self.aenv.level
    }

    /// Render `n` samples into `l`, `r` (added) from the oscillator sets
    /// `sets`; `key` is the note the filter tracks.
    pub fn render(
        &mut self,
        f: &Frame,
        m: &Mods,
        sets: &mut [OscSet],
        n: usize,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let os = f.os;
        let inv_fs = 1.0 / f.fs_os;
        let vint = f.vintage;
        // ---- per slice: pitch, drift, the parts of the cutoff that move slowly
        let drift_a = n as f32 / (0.6 * f.sr);
        let drift_period = (1.7 * f.sr) as u32;
        let mut base_inc = [[0.0f32; 3]; POOL];
        let mut pan = [(0.0f32, 0.0f32); POOL];
        let mut filt_drift = 0.0;
        let nsets = sets.len().min(POOL);
        for (si, s) in sets.iter_mut().enumerate().take(nsets) {
            if !s.active {
                continue;
            }
            s.pitch += (s.target - s.pitch) * f.glide_a;
            if (s.target - s.pitch).abs() < 1e-4 {
                s.pitch = s.target;
            }
            for o in 0..3 {
                let d = s.drift[o].step(n as u32, drift_period, drift_a);
                let cents = vint * (6.0 * d + 3.0 * s.offs[o]);
                let key = if o == 2 && !f.o3_kbd { 60.0 } else { s.pitch };
                let mut semis = key + s.detune + f.offset[o] + cents * 0.01;
                if !(o == 2 && !f.o3_kbd) {
                    semis += f.bend;
                }
                if o == 2 && f.o3_low {
                    semis -= 84.0;
                }
                let hz = 440.0 * exp2((semis - 69.0) / 12.0);
                base_inc[si][o] = (hz * inv_fs).min(0.45);
            }
            let fd = s.drift[3].step(n as u32, drift_period, drift_a);
            if si == 0 {
                filt_drift = vint * (0.12 * fd + 0.1 * s.offs[3]);
            }
            let p = s.pan.clamp(-1.0, 1.0);
            let a = (p + 1.0) * std::f32::consts::FRAC_PI_4;
            pan[si] = (
                a.cos() * std::f32::consts::SQRT_2,
                a.sin() * std::f32::consts::SQRT_2,
            );
        }
        let key = self.key as f32;
        let base = f.cutoff_log
            + f.key_track * (key - 60.0) / 12.0
            + f.vel_filter * 3.0 * (self.velocity - 1.0)
            + filt_drift;
        let vel_gain = 1.0 - f.vel_amp + f.vel_amp * self.velocity;
        let max_hz = (0.23 * f.fs_os).min(22000.0);
        let max_log = max_hz.log2();
        let pi_fs = std::f32::consts::PI * inv_fs;
        let gate_a = 1.0 / (0.004 * f.sr);
        let pan0 = if nsets == 1 { pan[0] } else { (1.0, 1.0) };
        for i in 0..n {
            let fe = self.fenv.tick(&f.fenv);
            let ae = self.aenv.tick(&f.aenv);
            // The modulation source for this sample.
            let src = match f.mod_src {
                0 => m.lfo[i],
                1 => sets[0].osc3,
                _ => sets[0].noise_mod,
            };
            let pf = if f.m_pitch != 0.0 {
                exp2(src * f.m_pitch * (1.0 / 12.0))
            } else {
                1.0
            };
            let pw = f.m_pw * src;
            let c_log = base + fe * f.contour_oct + src * f.m_filter;
            let cl = (c_log + m.sweep[0][i] * f.sweep_oct).clamp(3.3, max_log);
            self.cutoff_now = cl;
            let g_l = tan_pade(exp2(cl) * pi_fs);
            let g_r = if f.stereo {
                let cr = (c_log + m.sweep[1][i] * f.sweep_oct).clamp(3.3, max_log);
                tan_pade(exp2(cr) * pi_fs)
            } else {
                g_l
            };
            let mut ys = [[0.0f32; 2]; 2];
            for j in 0..os {
                // The mixer: every active set of this channel.
                let mut x = 0.0;
                for (si, s) in sets.iter_mut().enumerate().take(nsets) {
                    if !s.active {
                        continue;
                    }
                    if nsets > 1 && j == 0 {
                        let t = if s.gate_on { 1.0 } else { 0.0 };
                        s.gate += (t - s.gate) * gate_a;
                        if !s.gate_on && s.gate < 1e-3 {
                            s.gate = 0.0;
                            s.active = false;
                            continue;
                        }
                    }
                    let mut v = 0.0;
                    for o in 0..3 {
                        let inc = if o == 2 && f.mod_src == 1 {
                            base_inc[si][o]
                        } else {
                            (base_inc[si][o] * pf).min(0.45)
                        };
                        let p = s.phase[o];
                        let w = if o == 2 && f.o3_low {
                            wave_lfo(f.wave[o], p, pw)
                        } else {
                            wave(f.wave[o], p, inc, pw)
                        };
                        if o == 2 {
                            s.osc3 = w;
                        }
                        v += f.level[o] * w;
                        let np = p + inc;
                        s.phase[o] = if np >= 1.0 { np - 1.0 } else { np };
                    }
                    let nz = if f.pink {
                        s.noise.pink() * 2.2
                    } else {
                        s.noise.white()
                    };
                    s.noise_mod += (nz - s.noise_mod) * 0.02;
                    v += f.noise * nz;
                    x += if nsets > 1 { v * s.gate } else { v };
                }
                if self.ping > 0.0 {
                    let a = ((f.k - 3.6) * 1.25).clamp(0.0, 1.0) * 0.35;
                    self.ladder[0].kick(a);
                    self.ladder[1].kick(a);
                    self.ping = 0.0;
                }
                let xin = (0.5 * x + f.feedback * self.fb) * f.drive_in + 3e-5 * self.exc.bi();
                let yl = self.ladder[0].tick(xin, g_l, f.k, f.comp, f.two_pole);
                let yr = if f.stereo {
                    self.ladder[1].tick(xin, g_r, f.k, f.comp, f.two_pole)
                } else {
                    yl
                };
                ys[0][j] = yl;
                ys[1][j] = yr;
            }
            let (yl, yr) = if os == 2 {
                let a = self.down[0].down(ys[0]);
                let b = if f.stereo {
                    self.down[1].down(ys[1])
                } else {
                    a
                };
                (a, b)
            } else {
                (ys[0][0], ys[1][0])
            };
            self.fb = soft(yl * 1.5);
            let trem = 1.0 - f.m_amp * 0.5 * (1.0 - src.clamp(-1.0, 1.0));
            let amp = ae * vel_gain * trem * f.drive_out * f.unison_gain * 3.0;
            l[i] += yl * amp * m.gain[0][i] * pan0.0;
            r[i] += yr * amp * m.gain[1][i] * pan0.1;
        }
        if self.aenv.stage == Stage::Idle {
            self.active = false;
            for l in self.ladder.iter_mut() {
                l.reset();
            }
            self.fb = 0.0;
        }
    }
}
