//! The signal path: input gain, four slots in series, the Darkness macro,
//! stereo width, the global dry/wet mix, output gain and a safety limiter.
//! Also measures what the editor draws (slot energy, the output spectrum).
use crate::modules::{self, Ctl, Module, Tempo};
use crate::params::*;
use crate::util::{soft_limit, Svf, SUB};
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::{db_to_gain, Biquad, Ramp, Shape};
use niruaudio::shared::Shared;

/// Scope slots (`Shared::scope`): written by the audio thread...
pub const SCOPE_LEVEL: usize = 0; // four slot levels 0..1
pub const SCOPE_IN: usize = 4;
pub const SCOPE_OUT: usize = 5;
pub const SCOPE_SPEC: usize = 6;
pub const SPEC_BANDS: usize = 48;
pub const SCOPE_COUNT: usize = SCOPE_SPEC + SPEC_BANDS;
/// ...and by the editor only (the state of its displays).
pub const UI_PICK: usize = SCOPE_COUNT + 1; // 0 closed, 1..4 the slot's picker
pub const UI_HOVER: usize = SCOPE_COUNT + 2;
pub const UI_SEED: usize = SCOPE_COUNT + 3;
pub const SCOPE_LEN: usize = SCOPE_COUNT + 4;

const FFT_N: usize = 2048;
const HOP: usize = 1024;
/// Module changes crossfade over this long.
const FADE_S: f32 = 0.04;
/// Samples of a switched-off module's buffers cleared per block.
const CLEAR_BUDGET: usize = 8192;

/// The level shown for an RMS value: -60 dB .. 0 dB onto 0..1.
pub fn level_of(rms: f32) -> f32 {
    ((niruaudio::dsp::gain_to_db(rms) + 60.0) / 60.0).clamp(0.0, 1.0)
}

pub struct Slot {
    k: usize,
    sr: f32,
    mods: Vec<Box<dyn Module>>,
    cur: usize,
    prev: usize,
    fade: u32,
    fade_len: u32,
    dirty: [bool; MODULE_COUNT],
    clear_pos: [usize; MODULE_COUNT],
    sm: [f32; 4],
    mix: f32,
    started: bool,
    sm_k: f32,
    level_sq: f32,
}

impl Slot {
    pub fn new(sr: f32, k: usize) -> Self {
        Slot {
            k,
            sr,
            mods: modules::all(sr, 0x9e37_79b9u32.wrapping_mul(k as u32 + 1)),
            cur: OFF,
            prev: OFF,
            fade: 0,
            fade_len: (FADE_S * sr) as u32,
            dirty: [false; MODULE_COUNT],
            clear_pos: [0; MODULE_COUNT],
            sm: [0.5; 4],
            mix: 1.0,
            started: false,
            sm_k: 1.0 - (-(SUB as f32) / (0.025 * sr)).exp(),
            level_sq: 0.0,
        }
    }

    pub fn module(&self) -> usize {
        self.cur
    }

    /// Seconds the slot rings on after the input stops.
    pub fn tail(&self) -> f32 {
        let t = self.mods[self.cur].tail();
        if self.fade > 0 {
            t.max(self.mods[self.prev].tail())
        } else {
            t
        }
    }

    pub fn reset(&mut self) {
        for (i, m) in self.mods.iter_mut().enumerate() {
            m.reset();
            let mut pos = 0;
            while !m.clear(&mut pos, usize::MAX) {}
            self.dirty[i] = false;
            self.clear_pos[i] = 0;
        }
        self.fade = 0;
        self.prev = self.cur;
        self.started = false;
        self.level_sq = 0.0;
    }

    fn targets(&self, values: &[f32]) -> (usize, [f32; 4], f32) {
        let v = |j| values[slot_param(self.k, j)];
        let m = (v(S_MODULE).round().max(0.0) as usize).min(MODULE_COUNT - 1);
        let t = [0, 1, 2, 3].map(|j| (v(S_A + j) * 0.01).clamp(0.0, 1.0));
        (m, t, (v(S_MIX) * 0.01).clamp(0.0, 1.0))
    }

    /// Process any number of samples in place.
    /// `tempo`: the host tempo when Tempo Sync is on, its song position at
    /// the first of these samples.
    pub fn process(
        &mut self,
        values: &[f32],
        dark: f32,
        tempo: Option<Tempo>,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let (target, t, mix_t) = self.targets(values);
        if !self.started {
            self.started = true;
            self.sm = t;
            self.mix = mix_t;
            if target != self.cur {
                self.mods[target].reset();
            }
            self.cur = target;
            self.prev = target;
        }
        let mut sq = 0.0f32;
        let n = l.len();
        let mut at = 0;
        while at < n {
            let end = (at + SUB).min(n);
            let len = end - at;
            if target != self.cur && self.fade == 0 {
                self.prev = self.cur;
                self.cur = target;
                if self.dirty[target] {
                    let mut pos = self.clear_pos[target];
                    while !self.mods[target].clear(&mut pos, usize::MAX) {}
                    self.dirty[target] = false;
                }
                self.mods[target].reset();
                self.fade = self.fade_len.max(1);
            }
            for j in 0..4 {
                let d = t[j] - self.sm[j];
                self.sm[j] = if d.abs() < 1e-5 {
                    t[j]
                } else {
                    self.sm[j] + self.sm_k * d
                };
            }
            let ctl = Ctl {
                a: self.sm[0],
                b: self.sm[1],
                c: self.sm[2],
                d: self.sm[3],
                dark,
                tempo: tempo.map(|t| Tempo {
                    bps: t.bps,
                    pos: t.pos.map(|p| p + at as f64 / self.sr as f64 * t.bps),
                }),
                len,
            };
            self.mods[self.cur].set(&ctl);
            let (dl, dr) = (&mut l[at..end], &mut r[at..end]);
            let mut wl = [0.0f32; SUB];
            let mut wr = [0.0f32; SUB];
            wl[..len].copy_from_slice(dl);
            wr[..len].copy_from_slice(dr);
            self.mods[self.cur].process(&mut wl[..len], &mut wr[..len]);
            let fading = self.fade > 0;
            let mut ol = [0.0f32; SUB];
            let mut or = [0.0f32; SUB];
            if fading {
                ol[..len].copy_from_slice(dl);
                or[..len].copy_from_slice(dr);
                self.mods[self.prev].process(&mut ol[..len], &mut or[..len]);
            }
            let mix0 = self.mix;
            let dm = (mix_t - mix0) / len as f32;
            for i in 0..len {
                let (mut yl, mut yr) = (wl[i], wr[i]);
                if self.fade > 0 {
                    let p = 1.0 - self.fade as f32 / self.fade_len as f32;
                    let (s, c) = (p * std::f32::consts::FRAC_PI_2).sin_cos();
                    yl = ol[i] * c + yl * s;
                    yr = or[i] * c + yr * s;
                    self.fade -= 1;
                    if self.fade == 0 && self.prev != self.cur && self.prev != OFF {
                        self.dirty[self.prev] = true;
                        self.clear_pos[self.prev] = 0;
                    }
                }
                let m = mix0 + dm * (i + 1) as f32;
                let (xl, xr) = (dl[i], dr[i]);
                dl[i] = xl + (yl - xl) * m;
                dr[i] = xr + (yr - xr) * m;
                sq += dl[i] * dl[i] + dr[i] * dr[i];
            }
            self.mix = mix_t;
            at = end;
        }
        // Clean one switched-off module a little.
        if let Some(i) = (0..MODULE_COUNT)
            .find(|&i| self.dirty[i] && i != self.cur && !(self.fade > 0 && i == self.prev))
        {
            if self.mods[i].clear(&mut self.clear_pos[i], CLEAR_BUDGET) {
                self.dirty[i] = false;
                self.clear_pos[i] = 0;
            }
        }
        let ms = sq / (2 * n.max(1)) as f32;
        let k = (n as f32 / 4000.0).min(1.0);
        self.level_sq += k * (ms - self.level_sq);
    }

    pub fn level(&self) -> f32 {
        self.level_sq.max(0.0).sqrt()
    }
}

pub struct Engine {
    sr: f32,
    pub slots: Vec<Slot>,
    input: Ramp,
    output: Ramp,
    mix: Ramp,
    width: Ramp,
    dark: f32,
    dark_lp: [Svf; 2],
    shelf: [Biquad; 2],
    shelf_db: f32,
    // The spectrum of the output for the display.
    ring: Vec<f32>,
    ring_pos: usize,
    hop: usize,
    fft: Fft,
    win: Vec<f32>,
    bins: Vec<Complex>,
    bands: [f32; SPEC_BANDS],
    edges: [usize; SPEC_BANDS + 1],
    frames: u32,
    in_sq: f32,
    out_sq: f32,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let ramp = |v: f32| {
            let mut r = Ramp::new(v);
            r.set_len((0.02 * sr) as u32);
            r
        };
        let mut edges = [0usize; SPEC_BANDS + 1];
        for (k, e) in edges.iter_mut().enumerate() {
            let f = 30.0 * (18000.0f32 / 30.0).powf(k as f32 / SPEC_BANDS as f32);
            *e = ((f / sr * FFT_N as f32).round() as usize).clamp(1, FFT_N / 2 - 1);
        }
        Engine {
            sr,
            slots: (0..SLOTS).map(|k| Slot::new(sr, k)).collect(),
            input: ramp(1.0),
            output: ramp(1.0),
            mix: ramp(1.0),
            width: ramp(1.0),
            dark: 0.0,
            dark_lp: [Svf::default(); 2],
            shelf: [Biquad::default(); 2],
            shelf_db: f32::NAN,
            ring: vec![0.0; FFT_N],
            ring_pos: 0,
            hop: 0,
            fft: Fft::new(FFT_N),
            win: hann(FFT_N),
            bins: vec![Complex::ZERO; FFT_N],
            bands: [0.0; SPEC_BANDS],
            edges,
            frames: 0,
            in_sq: 0.0,
            out_sq: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for s in self.slots.iter_mut() {
            s.reset();
        }
        for f in self.dark_lp.iter_mut() {
            f.reset();
        }
        for b in self.shelf.iter_mut() {
            b.reset();
        }
        self.ring.fill(0.0);
        self.bands = [0.0; SPEC_BANDS];
    }

    /// Seconds of tail through the whole chain (the slots are in series).
    pub fn tail(&self) -> f32 {
        self.slots.iter().map(Slot::tail).sum()
    }

    fn design_dark(&mut self, dark: f32) {
        let sr = self.sr;
        let cut = 20000.0 * (1800.0f32 / 20000.0).powf(dark);
        for f in self.dark_lp.iter_mut() {
            f.set(sr, cut, 0.62);
        }
        let db = (5.0 * dark * 2.0).round() * 0.5;
        if db != self.shelf_db {
            self.shelf_db = db;
            for b in self.shelf.iter_mut() {
                b.design(Shape::LowShelf, sr, 110.0, 0.7, db);
            }
        }
    }

    /// `tempo`: the host tempo when Tempo Sync is on (song position at
    /// the first sample while the host plays).
    pub fn process(
        &mut self,
        values: &[f32],
        shared: Option<&Shared>,
        tempo: Option<Tempo>,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        self.input.set(db_to_gain(values[INPUT]));
        self.output.set(db_to_gain(values[OUTPUT]));
        self.mix.set(values[MIX] * 0.01);
        self.width.set(values[WIDTH] * 0.01);
        let dark_t = (values[DARKNESS] * 0.01).clamp(0.0, 1.0);
        const CHUNK: usize = 256;
        let n = l.len();
        let mut at = 0;
        while at < n {
            let end = (at + CHUNK).min(n);
            let len = end - at;
            let (bl, br) = (&mut l[at..end], &mut r[at..end]);
            let mut dry_l = [0.0f32; CHUNK];
            let mut dry_r = [0.0f32; CHUNK];
            dry_l[..len].copy_from_slice(bl);
            dry_r[..len].copy_from_slice(br);
            for i in 0..len {
                let g = self.input.next();
                bl[i] *= g;
                br[i] *= g;
                self.in_sq += dry_l[i] * dry_l[i] + dry_r[i] * dry_r[i];
            }
            // Darkness glides; the filters follow per chunk.
            let dd = dark_t - self.dark;
            self.dark = if dd.abs() < 1e-4 {
                dark_t
            } else {
                self.dark + dd * (len as f32 / (0.05 * self.sr)).min(1.0)
            };
            let dark = self.dark;
            self.design_dark(dark);
            let t = tempo.map(|t| Tempo {
                bps: t.bps,
                pos: t.pos.map(|p| p + at as f64 / self.sr as f64 * t.bps),
            });
            for s in self.slots.iter_mut() {
                s.process(values, dark, t, bl, br);
            }
            let amount = (dark * 12.0).min(1.0);
            for i in 0..len {
                let mut y = [bl[i], br[i]];
                for (ch, v) in y.iter_mut().enumerate() {
                    let lp = self.dark_lp[ch].lp(*v);
                    let s = self.shelf[ch].tick(*v + (lp - *v) * amount);
                    *v = s;
                }
                let w = self.width.next();
                let mid = 0.5 * (y[0] + y[1]);
                let side = 0.5 * (y[0] - y[1]) * w;
                let (wl, wr) = (mid + side, mid - side);
                let m = self.mix.next();
                let g = self.output.next();
                let ol = soft_limit((dry_l[i] + (wl - dry_l[i]) * m) * g, 0.98);
                let or = soft_limit((dry_r[i] + (wr - dry_r[i]) * m) * g, 0.98);
                bl[i] = ol;
                br[i] = or;
                self.out_sq += ol * ol + or * or;
                self.ring[self.ring_pos] = 0.5 * (ol + or);
                self.ring_pos = (self.ring_pos + 1) % FFT_N;
                self.hop += 1;
                if self.hop >= HOP {
                    self.hop = 0;
                    self.analyse();
                    if let Some(sh) = shared {
                        self.publish(sh);
                    }
                }
            }
            at = end;
        }
    }

    fn analyse(&mut self) {
        for i in 0..FFT_N {
            let s = self.ring[(self.ring_pos + i) % FFT_N];
            self.bins[i] = Complex::new(s * self.win[i], 0.0);
        }
        self.fft.forward(&mut self.bins);
        // Hann gain and a full-scale sine at about 0 dB.
        let norm = 4.0 / FFT_N as f32;
        for k in 0..SPEC_BANDS {
            let (a, b) = (self.edges[k], self.edges[k + 1].max(self.edges[k] + 1));
            let mut p = 0.0f32;
            for bin in &self.bins[a..b] {
                p = p.max(bin.norm_sqr());
            }
            let db = 10.0 * (p * norm * norm).max(1e-12).log10();
            // -84 dB .. -6 dB onto 0..1, falling slowly.
            let v = ((db + 84.0) / 78.0).clamp(0.0, 1.0);
            self.bands[k] = v.max(self.bands[k] - 0.06);
        }
    }

    fn publish(&mut self, sh: &Shared) {
        let scope = &sh.scope;
        if scope.len() < SCOPE_LEN {
            return;
        }
        for (k, s) in self.slots.iter().enumerate() {
            scope[SCOPE_LEVEL + k].set(level_of(s.level()));
        }
        let per = (2 * HOP) as f32;
        scope[SCOPE_IN].set(level_of((self.in_sq / per).sqrt()));
        scope[SCOPE_OUT].set(level_of((self.out_sq / per).sqrt()));
        self.in_sq = 0.0;
        self.out_sq = 0.0;
        for (k, b) in self.bands.iter().enumerate() {
            scope[SCOPE_SPEC + k].set(*b);
        }
        self.frames = self.frames.wrapping_add(1);
        scope[SCOPE_COUNT].set((self.frames % 100_000) as f32);
    }
}
