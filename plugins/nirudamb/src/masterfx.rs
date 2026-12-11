//! The master bus's 0.19 stages: Distance, Shimmer down, Freeze, Space
//! (NIRUSPACE's convolver with the dark rooms) and Breath. The bus calls
//! them at their places (see `master.rs`); each costs nothing while off.
#![allow(clippy::needless_range_loop)]
use crate::master::SLICE;
use crate::params::*;
use niruaudio::engines::dark::modules::{spectral::Spectral, Ctl, Module};
use niruaudio::engines::dark::util::SUB;
use niruaudio::engines::drone::dsp::{svf_coefs, Svf};
use niruaudio::engines::space::Convolver;

/// Distance's pre-delay at most (seconds).
const PRE_MAX_S: f32 = 0.09;
/// Shimmer's pitch shifter: grain length (seconds) and buffer.
const SHIFT_S: f32 = 0.06;
const SHIFT_LEN: usize = 16384;
/// Freeze: samples fed to the spectrum before it holds.
const FREEZE_LEARN: u32 = 4096;

/// An octave-down shifter: two read heads sweep through a delay line at
/// half speed, crossfaded with a sine window.
struct OctDown {
    buf: [Box<[f32]>; 2],
    w: usize,
    ph: f32,
    grain: f32,
}

impl OctDown {
    fn new(sr: f32) -> Self {
        OctDown {
            buf: [
                vec![0.0; SHIFT_LEN].into_boxed_slice(),
                vec![0.0; SHIFT_LEN].into_boxed_slice(),
            ],
            w: 0,
            ph: 0.0,
            grain: (SHIFT_S * sr).min((SHIFT_LEN / 3) as f32),
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        self.ph = 0.0;
    }

    #[inline]
    fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mask = SHIFT_LEN - 1;
        self.buf[0][self.w] = l;
        self.buf[1][self.w] = r;
        // Half speed: the delay grows by half a sample per sample.
        self.ph += 0.5 / self.grain;
        if self.ph >= 1.0 {
            self.ph -= 1.0;
        }
        let mut out = (0.0, 0.0);
        for h in 0..2 {
            let p = (self.ph + 0.5 * h as f32).fract();
            let d = 2.0 + p * self.grain;
            let g = (std::f32::consts::PI * p).sin();
            let pos = self.w as f32 - d;
            let pos = if pos < 0.0 {
                pos + SHIFT_LEN as f32
            } else {
                pos
            };
            let i0 = pos as usize & mask;
            let i1 = (i0 + 1) & mask;
            let f = pos - pos.floor();
            out.0 += g * (self.buf[0][i0] + (self.buf[0][i1] - self.buf[0][i0]) * f);
            out.1 += g * (self.buf[1][i0] + (self.buf[1][i1] - self.buf[1][i0]) * f);
        }
        self.w = (self.w + 1) & mask;
        // Two sine windows half a period apart add up to about 1.27.
        (out.0 * 0.78, out.1 * 0.78)
    }
}

pub struct MasterFx {
    sr: f32,
    // Distance.
    dist_lp: [Svf; 2],
    pre: [Box<[f32]>; 2],
    pre_w: usize,
    dist_g: f32,
    // Shimmer.
    shift: OctDown,
    shim_l: [f32; SLICE],
    shim_r: [f32; SLICE],
    shim_g: f32,
    // Freeze.
    freeze: Box<Spectral>,
    fz_site: usize,
    learn: u32,
    pub freeze_level: f32,
    fz_l: [f32; SUB],
    fz_r: [f32; SUB],
    // Space.
    space: Option<Box<Convolver>>,
    space_next: Option<Option<Box<Convolver>>>,
    pub space_trash: Option<Box<Convolver>>,
    space_g: f32,
    space_cold: bool,
    sp_l: [f32; SLICE],
    sp_r: [f32; SLICE],
    // Breath.
    breath_g: f32,
}

impl MasterFx {
    pub fn new(sr: f32) -> Self {
        let pre_len = ((PRE_MAX_S * sr) as usize + 4).next_power_of_two();
        MasterFx {
            sr,
            dist_lp: [Svf::default(); 2],
            pre: [
                vec![0.0; pre_len].into_boxed_slice(),
                vec![0.0; pre_len].into_boxed_slice(),
            ],
            pre_w: 0,
            dist_g: 0.0,
            shift: OctDown::new(sr),
            shim_l: [0.0; SLICE],
            shim_r: [0.0; SLICE],
            shim_g: 0.0,
            freeze: Box::new(Spectral::new(sr, 0xf2ee)),
            fz_site: 0,
            learn: 0,
            freeze_level: 0.0,
            fz_l: [0.0; SUB],
            fz_r: [0.0; SUB],
            space: None,
            space_next: None,
            space_trash: None,
            space_g: 0.0,
            space_cold: true,
            sp_l: [0.0; SLICE],
            sp_r: [0.0; SLICE],
            breath_g: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for s in self.dist_lp.iter_mut() {
            s.reset();
        }
        for b in self.pre.iter_mut() {
            b.fill(0.0);
        }
        self.shift.reset();
        self.shim_l.fill(0.0);
        self.shim_r.fill(0.0);
        self.freeze.reset();
        self.fz_site = 0;
        self.freeze_level = 0.0;
        if let Some(s) = self.space.as_mut() {
            s.reset();
        }
        self.dist_g = 0.0;
        self.shim_g = 0.0;
        self.breath_g = 0.0;
    }

    /// A new Space convolver (None: off). It takes over once the old one
    /// has faded out.
    pub fn set_space(&mut self, c: Option<Box<Convolver>>) {
        if let Some(Some(old)) = self.space_next.take() {
            // Never played: to the bin. The caller only hands a new one
            // over when the bin is empty (`space_busy`).
            self.space_trash = Some(old);
        }
        self.space_next = Some(c);
    }

    /// A room is in place.
    pub fn has_space(&self) -> bool {
        self.space.is_some()
    }

    /// Something for the loader to collect, or a change still fading.
    pub fn space_busy(&self) -> bool {
        self.space_trash.is_some() || self.space_next.is_some()
    }

    pub fn tail_s(v: &[f32]) -> f32 {
        let space: f32 = if v[SPACE] as usize > 0 { 9.0 } else { 0.0 };
        let shim = 6.0 * v[SHIMMER] * 0.01;
        space.max(shim)
    }

    /// Distance, before the sends return: `ml`, `mr` the channels' mix,
    /// `bl`, `br` the reverb send (Distance sends more and later).
    pub fn distance(
        &mut self,
        v: &[f32],
        k: f32,
        ml: &mut [f32],
        mr: &mut [f32],
        bl: &mut [f32],
        br: &mut [f32],
    ) {
        let d = self.dist_g + ((v[DISTANCE] * 0.01).clamp(0.0, 1.0) - self.dist_g) * k;
        self.dist_g = d;
        let n = ml.len();
        let mask = self.pre[0].len() - 1;
        if d < 1e-4 {
            // Keep the pre-delay line current.
            for i in 0..n {
                self.pre[0][self.pre_w] = bl[i];
                self.pre[1][self.pre_w] = br[i];
                self.pre_w = (self.pre_w + 1) & mask;
            }
            return;
        }
        // Air: the highs go first, then the level; the room takes over.
        let fc = (18000.0 * (-4.2 * d).exp2()).max(300.0);
        let c = svf_coefs(self.sr, fc, 0.7);
        let g = niruaudio::dsp::db_to_gain(-10.0 * d);
        let delay = (d * PRE_MAX_S * self.sr) as usize;
        for i in 0..n {
            let a = self.dist_lp[0].tick(ml[i], &c).0;
            let b = self.dist_lp[1].tick(mr[i], &c).0;
            let (a0, b0) = (ml[i], mr[i]);
            ml[i] = a0 + (a * g - a0) * d.sqrt();
            mr[i] = b0 + (b * g - b0) * d.sqrt();
            // The reverb hears more, later.
            self.pre[0][self.pre_w] = bl[i] + 0.5 * d * a0;
            self.pre[1][self.pre_w] = br[i] + 0.5 * d * b0;
            let j = (self.pre_w + mask + 1 - delay) & mask;
            bl[i] = self.pre[0][j];
            br[i] = self.pre[1][j];
            self.pre_w = (self.pre_w + 1) & mask;
        }
    }

    /// Shimmer down, before the reverb: the last slice's octave-down
    /// return into the send.
    pub fn shimmer_in(&mut self, v: &[f32], k: f32, bl: &mut [f32], br: &mut [f32]) {
        self.shim_g += ((v[SHIMMER] * 0.01).clamp(0.0, 1.0) - self.shim_g) * k;
        if self.shim_g < 1e-4 {
            return;
        }
        let fb = 0.62 * self.shim_g;
        for i in 0..bl.len() {
            bl[i] += self.shim_l[i] * fb;
            br[i] += self.shim_r[i] * fb;
        }
    }

    /// After the reverb: shift its output down an octave for the next
    /// slice, and add some of it to the mix.
    pub fn shimmer_out(&mut self, ra: &[f32], rb: &[f32], ml: &mut [f32], mr: &mut [f32]) {
        let n = ra.len();
        if self.shim_g < 1e-4 {
            self.shim_l[..n].fill(0.0);
            self.shim_r[..n].fill(0.0);
            return;
        }
        for i in 0..n {
            let (a, b) = self.shift.tick(ra[i], rb[i]);
            self.shim_l[i] = a;
            self.shim_r[i] = b;
            ml[i] += a * 0.5 * self.shim_g;
            mr[i] += b * 0.5 * self.shim_g;
        }
    }

    /// Freeze at `site` (1 after the reverb, `src` its return; 2 after
    /// Space, `src` the mix): when Freeze names this site the spectrum is
    /// learnt for a moment, then held and faded in over the mix.
    pub fn freeze(
        &mut self,
        v: &[f32],
        site: usize,
        src_l: &[f32],
        src_r: &[f32],
        ml: &mut [f32],
        mr: &mut [f32],
    ) {
        let sel = v[FREEZE] as usize;
        if self.fz_site == 0 && sel == site {
            self.fz_site = site;
            self.freeze.reset();
            self.learn = FREEZE_LEARN;
        }
        if self.fz_site != site {
            return;
        }
        let want = sel == site;
        let n = ml.len();
        let up = 1.0 - (-(SUB as f32) / (0.4 * self.sr)).exp();
        let down = 1.0 - (-(SUB as f32) / (0.8 * self.sr)).exp();
        let mut at = 0;
        while at < n {
            let len = (n - at).min(SUB);
            self.fz_l[..len].copy_from_slice(&src_l[at..at + len]);
            self.fz_r[..len].copy_from_slice(&src_r[at..at + len]);
            let learning = self.learn > 0;
            let ctl = Ctl {
                a: if learning { 0.0 } else { 1.0 },
                b: 0.25,
                c: 0.35,
                d: 0.45,
                dark: 0.5,
                tempo: None,
                len,
            };
            self.freeze.set(&ctl);
            self.freeze
                .process(&mut self.fz_l[..len], &mut self.fz_r[..len]);
            self.learn = self.learn.saturating_sub(len as u32);
            let target = if want && !learning { 1.0 } else { 0.0 };
            let k = if target > self.freeze_level { up } else { down };
            let l0 = self.freeze_level;
            self.freeze_level += (target - self.freeze_level) * k;
            for i in 0..len {
                let t = (i + 1) as f32 / len as f32;
                let g = (l0 + (self.freeze_level - l0) * t) * 0.9;
                ml[at + i] += self.fz_l[i] * g;
                mr[at + i] += self.fz_r[i] * g;
            }
            at += len;
        }
        if !want && self.freeze_level < 1e-4 {
            self.fz_site = 0;
            self.freeze_level = 0.0;
        }
    }

    /// Space: the convolver over the mix, Space Mix wet.
    pub fn space(&mut self, v: &[f32], k: f32, ml: &mut [f32], mr: &mut [f32]) {
        let n = ml.len();
        let mix = (v[SPACE_MIX] * 0.01).clamp(0.0, 1.0);
        let on = v[SPACE] as usize > 0;
        // A change waits until the old room has faded out (40 ms).
        let fade_k = 1.0 - (-(n as f32) / (0.012 * self.sr)).exp();
        let target = if self.space_next.is_some() || !on || self.space.is_none() {
            0.0
        } else {
            mix
        };
        let kk = if self.space_next.is_some() { fade_k } else { k };
        let g0 = self.space_g;
        self.space_g += (target - self.space_g) * kk;
        if self.space_next.is_some() && self.space_g < 1e-3 {
            self.space_g = 0.0;
            // Only when the bin is empty (nothing is freed here).
            if self.space_trash.is_none() {
                if let Some(next) = self.space_next.take() {
                    self.space_trash = std::mem::replace(&mut self.space, next);
                }
            }
        }
        let g1 = self.space_g;
        let Some(conv) = self.space.as_mut() else {
            return;
        };
        if g0 < 1e-5 && g1 < 1e-5 {
            // Not heard: let it rest (its buffers empty when it next runs
            // from silence, the convolver's own idle skip).
            if !self.space_cold {
                conv.reset();
                self.space_cold = true;
            }
            return;
        }
        self.space_cold = false;
        self.sp_l[..n].copy_from_slice(ml);
        self.sp_r[..n].copy_from_slice(mr);
        conv.process(&mut self.sp_l[..n], &mut self.sp_r[..n]);
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let g = g0 + (g1 - g0) * t;
            // The dry stays, a little lower as the room grows.
            ml[i] = ml[i] * (1.0 - 0.4 * g) + self.sp_l[i] * g;
            mr[i] = mr[i] * (1.0 - 0.4 * g) + self.sp_r[i] * g;
        }
    }

    /// Breath: the mix ducks on every step of Breath Rate and swells back,
    /// like breathing (a tempo-synced pump).
    pub fn breath(
        &mut self,
        v: &[f32],
        k: f32,
        beats: f64,
        beat_step: f64,
        ml: &mut [f32],
        mr: &mut [f32],
    ) {
        self.breath_g += ((v[BREATH] * 0.01).clamp(0.0, 1.0) - self.breath_g) * k;
        let depth = self.breath_g;
        if depth < 1e-4 {
            return;
        }
        let rate = SYNC_BEATS[(v[BREATH_RATE] as usize).min(SYNC_BEATS.len() - 1)];
        for i in 0..ml.len() {
            let ph = ((beats + i as f64 * beat_step) / rate).fract() as f32;
            // Down in the first 4 %, then a slow swell back up.
            let shape = if ph < 0.04 {
                ph / 0.04
            } else {
                let x = (ph - 0.04) / 0.96;
                1.0 - x * x * (3.0 - 2.0 * x)
            };
            let g = 1.0 - 0.85 * depth * shape;
            ml[i] *= g;
            mr[i] *= g;
        }
    }
}
