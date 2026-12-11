//! The master bus's 0.19 stages: Distance, Shimmer down, Freeze, Space
//! (NIRUSPACE's convolver with the dark rooms) and Breath. The bus calls
//! them at their places (see `master.rs`); each costs nothing while off.
#![allow(clippy::needless_range_loop)]
use crate::master::SLICE;
use crate::params::*;

/// Space's last choice, the user's impulse response.
const SPACES_USER: usize = SPACES.len() - 1;
use niruaudio::engines::dark::modules::{spectral::Spectral, Ctl, Module};
use niruaudio::engines::dark::util::SUB;
use niruaudio::engines::drone::dsp::{svf_coefs, Svf};
use niruaudio::engines::space::Convolver;

/// Distance's pre-delay at most (seconds).
const PRE_MAX_S: f32 = 0.09;
/// Shimmer's pitch shifter: grain length (seconds) and buffer.
const SHIFT_S: f32 = 0.06;
const SHIFT_LEN: usize = 16384;
/// Shimmer's return: high-passed here (Hz) and held below this peak
/// level (a limiter in the loop, then a soft clip).
const SHIM_HP_HZ: f32 = 35.0;
const SHIM_CEIL: f32 = 0.5;
/// Freeze: samples fed to the spectrum before it holds.
const FREEZE_LEARN: u32 = 4096;

/// A soft clip that leaves the level alone below about 0.7 x SHIM_CEIL
/// and never passes 1.5 x SHIM_CEIL.
#[inline]
fn soft(x: f32) -> f32 {
    let t = 0.7 * SHIM_CEIL;
    let a = x.abs();
    if a <= t {
        x
    } else {
        let room = 0.8 * SHIM_CEIL;
        let y = t + room * (a - t) / (room + (a - t));
        y.copysign(x)
    }
}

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
    /// The return's high-pass (each pass shifts down an octave: without
    /// it the loop piles up energy below hearing).
    shim_hp: [Svf; 2],
    shim_hpc: [f32; 4],
    /// The loop's level follower (a limiter in the feedback path).
    shim_env: f32,
    shim_rel: f32,
    /// Set when the reverb's or the shimmer's state went non-finite: the
    /// bus resets them (`Master` checks it after each slice).
    pub blown: bool,
    // Freeze.
    freeze: Box<Spectral>,
    fz_site: usize,
    learn: u32,
    pub freeze_level: f32,
    fz_l: [f32; SUB],
    fz_r: [f32; SUB],
    // Space. The room the patch starts with is made with the instance
    // (off the audio thread), so a patch renders the same however fast
    // the loader is; the loader makes the other rooms in the background a
    // little later (or at once when one is chosen first), and a user IR
    // when it is chosen; they stay. `space` plays, `space_next` (with its
    // kind) takes over once it has faded out; a room chosen before it is
    // made waits there while the room playing goes on.
    space: Option<Box<Convolver>>,
    space_kind: usize,
    space_next: Option<(usize, Option<Box<Convolver>>)>,
    rooms: [Option<Box<Convolver>>; 4],
    user: Option<Box<Convolver>>,
    user_gen: u32,
    space_gen: u32,
    /// Convolvers for the loader to free (never freed here).
    pub space_trash: [Option<Box<Convolver>>; 3],
    space_g: f32,
    space_cold: bool,
    sp_l: [f32; SLICE],
    sp_r: [f32; SLICE],
    // Breath.
    breath_g: f32,
}

/// The built-in rooms' impulse responses, made once per sample rate in
/// the process (a new instance then only builds its convolvers).
pub(crate) fn room_ir(kind: usize, sr: f32) -> Option<std::sync::Arc<Vec<Vec<f32>>>> {
    type Cache = Vec<(usize, u32, std::sync::Arc<Vec<Vec<f32>>>)>;
    static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
    let key = (kind, sr as u32);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = c.iter().find(|x| (x.0, x.1) == key) {
        return Some(x.2.clone());
    }
    // Made once at 48 kHz and resampled for other rates (making a room
    // at 192 kHz takes seconds; a host may try several rates).
    const BASE: u32 = 48000;
    let base = match c.iter().find(|x| (x.0, x.1) == (kind, BASE)) {
        Some(x) => x.2.clone(),
        None => {
            let ir = std::sync::Arc::new(crate::live::space_ir(kind, "", BASE as f32)?);
            c.push((kind, BASE, ir.clone()));
            ir
        }
    };
    if key.1 == BASE {
        return Some(base);
    }
    let ratio = BASE as f64 / sr as f64;
    let n = (base[0].len() as f64 / ratio) as usize;
    let ir: Vec<Vec<f32>> = base
        .iter()
        .map(|b| {
            (0..n)
                .map(|i| {
                    let p = i as f64 * ratio;
                    let k = p as usize;
                    let f = (p - k as f64) as f32;
                    let a = b.get(k).copied().unwrap_or(0.0);
                    let d = b.get(k + 1).copied().unwrap_or(0.0);
                    a + (d - a) * f
                })
                .collect()
        })
        .collect();
    // As loud as the room made at this rate.
    let mut ir = niruaudio::engines::space::Ir { ch: ir };
    ir.normalise(sr);
    let ir = std::sync::Arc::new(ir.ch);
    c.push((key.0, key.1, ir.clone()));
    Some(ir)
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
            shim_hp: [Svf::default(); 2],
            shim_hpc: svf_coefs(sr, SHIM_HP_HZ, std::f32::consts::SQRT_2),
            shim_env: 0.0,
            shim_rel: (-1.0 / (0.25 * sr)).exp(),
            blown: false,
            freeze: Box::new(Spectral::new(sr, 0xf2ee)),
            fz_site: 0,
            learn: 0,
            freeze_level: 0.0,
            fz_l: [0.0; SUB],
            fz_r: [0.0; SUB],
            space: None,
            space_kind: 0,
            space_next: None,
            rooms: [None, None, None, None],
            user: None,
            user_gen: 0,
            space_gen: 0,
            space_trash: [None, None, None],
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
        self.shim_reset();
        self.freeze.reset();
        self.fz_site = 0;
        self.freeze_level = 0.0;
        if let Some(s) = self.space.as_mut() {
            s.reset();
        }
        self.space_g = 0.0;
        self.dist_g = 0.0;
        self.shim_g = 0.0;
        self.breath_g = 0.0;
    }

    /// Make built-in room `kind` now (not on the audio thread: when the
    /// instance is made, for the Space it starts with). True if made.
    pub fn prebuild_room(&mut self, kind: usize) -> bool {
        if !(1..=4).contains(&kind) || self.rooms[kind - 1].is_some() {
            return false;
        }
        self.rooms[kind - 1] = room_ir(kind, self.sr).map(|ir| Box::new(Convolver::new(&ir)));
        self.rooms[kind - 1].is_some()
    }

    /// Built-in room `k` from the loader. The caller only hands one over
    /// when the bin is empty (`space_busy`).
    pub fn add_room(&mut self, k: usize, mut c: Box<Convolver>) {
        let playing = self.space_kind == k && self.space.is_some();
        let coming = matches!(&self.space_next, Some((n, Some(_))) if *n == k);
        if !(1..=4).contains(&k) || self.rooms[k - 1].is_some() || playing || coming {
            self.bin(c);
            return;
        }
        c.reset();
        self.rooms[k - 1] = Some(c);
    }

    /// A new user impulse response from the loader (None: none). The
    /// caller only hands one over when the bin is empty (`space_busy`).
    pub fn set_space(&mut self, c: Option<Box<Convolver>>) {
        if let Some(old) = std::mem::replace(&mut self.user, c) {
            self.bin(old);
        }
        self.user_gen = self.user_gen.wrapping_add(1);
    }

    /// A convolver of kind `k` goes back where it is kept (a room to its
    /// shelf, a user IR to the bin unless it is still the current one).
    fn shelve(&mut self, k: usize, gen: u32, c: Option<Box<Convolver>>) {
        let Some(mut c) = c else {
            return;
        };
        c.reset();
        match k {
            1..=4 => self.rooms[k - 1] = Some(c),
            _ if gen == self.user_gen && self.user.is_none() => self.user = Some(c),
            _ => self.bin(c),
        }
    }

    fn bin(&mut self, c: Box<Convolver>) {
        if let Some(slot) = self.space_trash.iter_mut().find(|s| s.is_none()) {
            *slot = Some(c);
        } else {
            // Cannot happen (changes wait for an empty bin); never free
            // on the audio thread.
            std::mem::forget(c);
        }
    }

    /// Start a change to kind `want` when it is not already playing or
    /// coming.
    fn choose_space(&mut self, want: usize) {
        let room = (1..=4).contains(&want);
        // A room that was not made yet when chosen joins once it is.
        if room && self.rooms[want - 1].is_some() {
            if let Some((k, c @ None)) = self.space_next.as_mut() {
                if *k == want {
                    *c = self.rooms[want - 1].take();
                }
            }
        }
        let coming = self.space_next.as_ref().map(|n| n.0);
        let late_room = room && self.space.is_none() && self.rooms[want - 1].is_some();
        let current_ok = self.space_kind == want
            && (want != SPACES_USER || self.space_gen == self.user_gen)
            && !late_room;
        if coming == Some(want) || (coming.is_none() && current_ok) {
            return;
        }
        if let Some((k, c)) = self.space_next.take() {
            self.shelve(k, self.user_gen, c);
        }
        if current_ok {
            return;
        }
        let c = match want {
            1..=4 => self.rooms[want - 1].take(),
            SPACES_USER => self.user.take(),
            _ => None,
        };
        self.space_next = Some((want, c));
    }

    /// A room is in place.
    pub fn has_space(&self) -> bool {
        self.space.is_some()
    }

    /// Space's wet level now (0 while a change fades through silence).
    #[cfg(test)]
    pub fn space_level(&self) -> f32 {
        self.space_g
    }

    /// Something for the loader to collect, or a change still fading (a
    /// room still to be made, waiting in `space_next`, is not: it is what
    /// the loader is about to hand over).
    pub fn space_busy(&self) -> bool {
        self.space_trash.iter().any(|t| t.is_some())
            || self
                .space_next
                .as_ref()
                .is_some_and(|n| !self.waiting_for(n))
    }

    /// A built-in room chosen before it was made, while another room
    /// plays: that one plays on until the new one arrives.
    fn waiting_for(&self, next: &(usize, Option<Box<Convolver>>)) -> bool {
        (1..=4).contains(&next.0) && next.1.is_none() && self.space.is_some()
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
    /// slice, and add some of it to the mix. The return is high-passed
    /// and limited, so the loop (send, reverb, octave down, send) can
    /// never run away however long a chord is held; a non-finite value
    /// resets the loop (and asks the bus to reset the reverb).
    pub fn shimmer_out(&mut self, ra: &[f32], rb: &[f32], ml: &mut [f32], mr: &mut [f32]) {
        let n = ra.len();
        if self.shim_g < 1e-4 {
            self.shim_l[..n].fill(0.0);
            self.shim_r[..n].fill(0.0);
            return;
        }
        let c = self.shim_hpc;
        let k = c[3];
        for i in 0..n {
            let (a, b) = self.shift.tick(ra[i], rb[i]);
            let (la, ba) = self.shim_hp[0].tick(a, &c);
            let (lb, bb) = self.shim_hp[1].tick(b, &c);
            let a = a - k * ba - la;
            let b = b - k * bb - lb;
            // The limiter: instant attack, 250 ms release.
            let x = a.abs().max(b.abs());
            self.shim_env = if x > self.shim_env {
                x
            } else {
                x + (self.shim_env - x) * self.shim_rel
            };
            let g = if self.shim_env > SHIM_CEIL {
                SHIM_CEIL / self.shim_env
            } else {
                1.0
            };
            let a = soft(a * g);
            let b = soft(b * g);
            self.shim_l[i] = a;
            self.shim_r[i] = b;
            ml[i] += a * 0.5 * self.shim_g;
            mr[i] += b * 0.5 * self.shim_g;
        }
        if !(self.shim_env.is_finite() && self.shim_l[n - 1].is_finite()) {
            self.shim_reset();
            self.blown = true;
        }
    }

    /// The shimmer loop back to silence.
    pub fn shim_reset(&mut self) {
        self.shift.reset();
        for s in self.shim_hp.iter_mut() {
            s.reset();
        }
        self.shim_l.fill(0.0);
        self.shim_r.fill(0.0);
        self.shim_env = 0.0;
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
        let want = (v[SPACE] as usize).min(SPACES_USER);
        self.choose_space(want);
        let on = want > 0;
        // A change waits until the old room has faded out (40 ms); a room
        // still being made lets the old one play on meanwhile, so a first
        // choice is never silent.
        let changing = self
            .space_next
            .as_ref()
            .is_some_and(|nx| !self.waiting_for(nx));
        let fade_k = 1.0 - (-(n as f32) / (0.012 * self.sr)).exp();
        let target = if changing || !on || self.space.is_none() {
            0.0
        } else {
            mix
        };
        let kk = if changing { fade_k } else { k };
        let g0 = self.space_g;
        self.space_g += (target - self.space_g) * kk;
        if changing && self.space_g < 1e-3 {
            self.space_g = 0.0;
            // Only when the bin is empty (nothing is freed here).
            if self.space_trash.iter().all(|t| t.is_none()) {
                if let Some((k, next)) = self.space_next.take() {
                    let old = std::mem::replace(&mut self.space, next);
                    let (ok, og) = (self.space_kind, self.space_gen);
                    self.space_kind = k;
                    self.space_gen = self.user_gen;
                    self.space_cold = true;
                    if let Some(c) = self.space.as_mut() {
                        c.reset();
                    }
                    self.shelve(ok, og, old);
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
