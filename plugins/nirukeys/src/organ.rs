//! The tonewheel organ: 91 wheels turning all the time (while the organ
//! sounds), nine drawbars per key through key contacts that close one by
//! one (the click), single-trigger percussion, leakage, and the scanner
//! vibrato and chorus.
use crate::dsp::*;
use crate::params::*;

pub const WHEELS: usize = 91;
/// MIDI key of wheel 0 (C1, 32.7 Hz).
const WHEEL0: i32 = 24;
/// The organ's manual: C2..C7 sound, keys outside fold into it.
const KEYS: usize = 128;

/// Drawbar gain for a drawbar step 0..8 (about 3 dB a step).
pub fn drawbar_gain(step: f32) -> f32 {
    if step <= 0.0 {
        0.0
    } else {
        10f32.powf(-(8.0 - step) * 3.0 / 20.0)
    }
}

/// The wheel a key's drawbar sounds, with foldback at both ends.
pub fn wheel_of(key: i32, semis: i32) -> usize {
    let mut w = key - WHEEL0 + semis;
    while w < 0 {
        w += 12;
    }
    while w >= WHEELS as i32 {
        w -= 12;
    }
    w as usize
}

#[derive(Clone, Copy, Default)]
struct Key {
    down: bool,
    sounding: bool,
    /// Contact gains 0..1 and their steps (per sample).
    contact: [f32; 9],
    delay: [u32; 9],
    step: [f32; 9],
    wheel: [u16; 9],
    perc_wheel: [u16; 2],
    /// Held by the sustain pedal.
    pedal: bool,
}

pub struct Organ {
    sr: f32,
    re: [f32; WHEELS],
    im: [f32; WHEELS],
    cr: [f32; WHEELS],
    ci: [f32; WHEELS],
    hz: [f32; WHEELS],
    out: [f32; WHEELS],
    keys: Box<[Key; KEYS]>,
    pub held: usize,
    pub sounding: usize,
    bars: [Smooth; 9],
    perc: f32,
    perc_k: f32,
    perc_gain: Smooth,
    rng: Rng,
    click: f32,
    click_amp: f32,
    click_bp: Svf,
    leak: Smooth,
    leak_env: f32,
    pitch: f32,
    a4: f32,
    // Scanner vibrato.
    vib_line: Delay,
    vib_phase: f32,
    vib_depth: Smooth,
    vib_mix: Smooth,
    vib_lp: Lp1,
    idle: u32,
}

pub const VIB_DEPTH_MS: [f32; 4] = [0.0, 0.12, 0.22, 0.36];

impl Organ {
    pub fn new(sr: f32) -> Self {
        let mut o = Organ {
            sr,
            re: [0.0; WHEELS],
            im: [0.0; WHEELS],
            cr: [1.0; WHEELS],
            ci: [0.0; WHEELS],
            hz: [0.0; WHEELS],
            out: [0.0; WHEELS],
            keys: Box::new([Key::default(); KEYS]),
            held: 0,
            sounding: 0,
            bars: [Smooth::new(0.0, sr, 12.0); 9],
            perc: 0.0,
            perc_k: 1.0,
            perc_gain: Smooth::new(0.0, sr, 10.0),
            rng: Rng::new(91),
            click: 0.0,
            click_amp: 0.0,
            click_bp: Svf::default(),
            leak: Smooth::new(0.0, sr, 30.0),
            leak_env: 0.0,
            pitch: 0.0,
            a4: 0.0,
            vib_line: Delay::new((sr * 0.004) as usize + 8),
            vib_phase: 0.0,
            vib_depth: Smooth::new(0.0, sr, 40.0),
            vib_mix: Smooth::new(0.0, sr, 40.0),
            vib_lp: Lp1::default(),
            idle: 0,
        };
        o.click_bp.set(sr, 3200.0, 0.9);
        o.vib_lp.set(sr, 6500.0);
        // Wheels start at spread phases, as on a real generator.
        let mut rng = Rng::new(7);
        for w in 0..WHEELS {
            let ph = rng.uni() * TAU;
            o.re[w] = ph.cos();
            o.im[w] = ph.sin();
        }
        o.retune(440.0, 1.0);
        o
    }

    pub fn reset(&mut self) {
        for k in self.keys.iter_mut() {
            *k = Key::default();
        }
        self.held = 0;
        self.sounding = 0;
        self.perc = 0.0;
        self.click = 0.0;
        self.leak_env = 0.0;
        self.vib_line.clear();
    }

    /// Wheel speeds for a tuning and a bend factor.
    pub fn retune(&mut self, a4: f32, pitch: f32) {
        if (a4 - self.a4).abs() < 1e-4 && (pitch - self.pitch).abs() < 1e-7 {
            return;
        }
        self.a4 = a4;
        self.pitch = pitch;
        for w in 0..WHEELS {
            let hz = key_hz((WHEEL0 + w as i32) as f32, a4) * pitch;
            self.hz[w] = hz;
            let a = (TAU * hz / self.sr).min(3.1);
            let (s, c) = a.sin_cos();
            self.cr[w] = c;
            self.ci[w] = s;
        }
    }

    pub fn note_on(&mut self, key: u8, values: &[f32]) {
        let k = key as usize;
        if self.keys[k].down {
            return;
        }
        // Single trigger: only when no other key is down.
        if self.held == 0 && values[PERC] as usize > 0 {
            self.perc = 1.0;
        }
        let fast = values[PERC_FAST] >= 0.5;
        self.perc_k = t60_gain(self.sr, if fast { 0.75 } else { 2.2 });
        let click = values[CLICK] * 0.01;
        let key_i = key as i32;
        let st = &mut self.keys[k];
        let was = st.sounding;
        st.down = true;
        st.pedal = false;
        st.sounding = true;
        for d in 0..9 {
            st.wheel[d] = wheel_of(key_i, DRAWBAR_SEMIS[d]) as u16;
            // Contacts close over about 1.5 ms, each one fast (click) or
            // softened (no click).
            let spread = (self.rng.uni() * 1.6e-3 * self.sr) as u32;
            st.delay[d] = if was { 0 } else { spread };
            let ramp = (0.15e-3 + (1.0 - click) * 5.0e-3) * self.sr;
            st.step[d] = 1.0 / ramp.max(1.0);
        }
        st.perc_wheel = [wheel_of(key_i, 12) as u16, wheel_of(key_i, 19) as u16];
        self.held += 1;
        if !was {
            self.sounding += 1;
        }
        self.click = 1.0;
        self.click_amp = 0.05 * click * click;
    }

    /// Key up: `sustain` holds it.
    pub fn note_off(&mut self, key: u8, sustain: bool, values: &[f32]) {
        let k = key as usize;
        if !self.keys[k].down {
            return;
        }
        self.keys[k].down = false;
        self.held = self.held.saturating_sub(1);
        if sustain {
            self.keys[k].pedal = true;
        } else {
            self.open(k, values);
        }
    }

    fn open(&mut self, k: usize, values: &[f32]) {
        let click = values[CLICK] * 0.01;
        let st = &mut self.keys[k];
        st.pedal = false;
        for d in 0..9 {
            st.delay[d] = (self.rng.uni() * 1.0e-3 * self.sr) as u32;
            let ramp = (0.2e-3 + (1.0 - click) * 6.0e-3) * self.sr;
            st.step[d] = -1.0 / ramp.max(1.0);
        }
        self.click = (self.click + 0.5).min(1.0);
        self.click_amp = self.click_amp.max(0.025 * click * click);
    }

    pub fn pedal_up(&mut self, values: &[f32]) {
        for k in 0..KEYS {
            if self.keys[k].pedal {
                self.open(k, values);
            }
        }
    }

    pub fn all_off(&mut self, values: &[f32]) {
        for k in 0..KEYS {
            if self.keys[k].down || self.keys[k].pedal {
                self.keys[k].down = false;
                self.open(k, values);
            }
        }
        self.held = 0;
    }

    /// True when anything sounds or rings out.
    pub fn busy(&self) -> bool {
        self.sounding > 0 || self.idle < (self.sr * 0.3) as u32
    }

    /// Render `n` samples of the organ (mono, before drive) into `out`.
    pub fn render(&mut self, values: &[f32], out: &mut [f32], n: usize) {
        if self.sounding == 0 && self.idle > (self.sr * 0.3) as u32 {
            // Nothing sounds: the wheels keep turning silently in the
            // phase sense, but nothing is computed.
            self.vib_tail(values, out, n);
            return;
        }
        let perc_on = values[PERC] as usize;
        let soft = values[PERC_SOFT] >= 0.5;
        let mut targets = [0.0f32; 9];
        for d in 0..9 {
            targets[d] = drawbar_gain(values[DRAWBAR + d]);
        }
        if perc_on > 0 {
            // The 1' drawbar is used by the percussion (B3 behaviour), and
            // normal percussion level takes a little from the drawbars.
            targets[8] = 0.0;
            if !soft {
                for t in targets.iter_mut() {
                    *t *= 0.84;
                }
            }
        }
        let perc_level = if perc_on == 0 {
            0.0
        } else if soft {
            0.5
        } else {
            1.0
        };
        let pw = if perc_on == 2 { 1 } else { 0 };
        let leak_target = values[LEAKAGE] * 0.01 * 0.0025;
        for m in out.iter_mut().take(n) {
            // The wheels: a slightly bent sine (the lowest wheels are
            // richer), as a real generator's wheels are not pure.
            for w in 0..WHEELS {
                let r = self.re[w] * self.cr[w] - self.im[w] * self.ci[w];
                let i = self.re[w] * self.ci[w] + self.im[w] * self.cr[w];
                self.re[w] = r;
                self.im[w] = i;
            }
            let mut leak_sum = 0.0;
            for w in 0..WHEELS {
                let s = self.im[w];
                let rich = if w < 12 { 0.12 } else { 0.03 };
                let v = s + rich * s * (3.0 - 4.0 * s * s);
                self.out[w] = v;
                leak_sum += v;
            }
            let mut g = [0.0f32; 9];
            for d in 0..9 {
                g[d] = self.bars[d].next(targets[d]);
            }
            let pg = self.perc_gain.next(perc_level);
            let mut y = 0.0;
            let mut ps = 0.0;
            let mut any = 0usize;
            for st in self.keys.iter_mut() {
                if !st.sounding {
                    continue;
                }
                any += 1;
                let mut live = false;
                for d in 0..9 {
                    if st.delay[d] > 0 {
                        st.delay[d] -= 1;
                    } else if st.step[d] != 0.0 {
                        st.contact[d] = (st.contact[d] + st.step[d]).clamp(0.0, 1.0);
                        if st.contact[d] == 0.0 || st.contact[d] == 1.0 {
                            st.step[d] = 0.0;
                        }
                    }
                    let c = st.contact[d];
                    if c > 0.0 {
                        y += g[d] * c * self.out[st.wheel[d] as usize];
                        live = true;
                    }
                    live |= st.step[d] != 0.0 || st.delay[d] > 0;
                }
                if st.down || st.pedal {
                    ps += self.out[st.perc_wheel[pw] as usize] * st.contact[4].max(st.contact[2]);
                }
                if !live {
                    st.sounding = false;
                }
            }
            if any == 0 {
                self.idle = self.idle.saturating_add(1);
            } else {
                self.idle = 0;
            }
            self.perc *= self.perc_k;
            y += ps * self.perc * pg * 0.9;
            // Leakage: every wheel faintly, only while the organ sounds.
            let active = if any > 0 { 1.0 } else { 0.0 };
            self.leak_env += (active - self.leak_env) * 0.0005;
            y += leak_sum * self.leak.next(leak_target) * self.leak_env;
            // The click: contact noise in the upper mids.
            if self.click > 1e-4 {
                let nz = self.rng.bi();
                y += self.click_bp.tick(nz).1 * self.click * self.click_amp;
                self.click *= 0.995;
            }
            *m += y * 0.045;
        }
        self.sounding = self.keys.iter().filter(|k| k.sounding).count();
        self.vib(values, out, n);
    }

    fn vib_tail(&mut self, values: &[f32], out: &mut [f32], n: usize) {
        self.idle = self.idle.saturating_add(n as u32);
        self.vib(values, out, n);
    }

    /// The scanner vibrato (V) and chorus (C, the vibrato mixed with the
    /// dry sound), with the line box's gentle top cut.
    fn vib(&mut self, values: &[f32], out: &mut [f32], n: usize) {
        let v = values[VIBRATO] as usize;
        let (depth, mix) = match v {
            0 => (0.0, 0.0),
            1..=3 => (VIB_DEPTH_MS[v], 1.0),
            _ => (VIB_DEPTH_MS[v - 3], 0.5),
        };
        let target = depth * 1e-3 * self.sr;
        let mix_t = if v == 0 { 0.0 } else { mix };
        let inc = 6.86 / self.sr;
        for x in out.iter_mut().take(n) {
            let d = self.vib_depth.next(target);
            let m = self.vib_mix.next(mix_t);
            self.vib_line.push(*x);
            if m < 1e-5 && d < 1e-3 {
                continue;
            }
            self.vib_phase += inc;
            if self.vib_phase >= 1.0 {
                self.vib_phase -= 1.0;
            }
            // A triangle-ish sweep like the scanner's.
            let tri = 1.0 - 2.0 * (2.0 * self.vib_phase - 1.0).abs();
            let wet = self.vib_line.read(d * (1.0 + tri));
            let wet = self.vib_lp.tick(wet);
            *x = *x * (1.0 - m) + wet * m;
        }
    }
}
