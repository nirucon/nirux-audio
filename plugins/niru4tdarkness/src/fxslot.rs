//! A track's effect slot (`params::FX_TYPES`): Tape, BBD Chorus, Lo-fi,
//! Soft Drive, Spring, Freeze and Granular.
//!
//! The suite's engines where they exist: Tape is the drone engine's tape
//! stage (NIRUDRONE, as NIRUDAMB's channels use it) with a worn capstan's
//! wow (`fx_kinds::Wow`); BBD Chorus is NIRUFX's chorus in its vintage
//! (bucket brigade) character with a dark tone; Freeze is NIRUDARK's
//! Spectral Freeze (spread over the blocks of each hop, as in NIRUDAMB)
//! and Granular NIRUDARK's Grain Cloud. Lo-fi, Soft Drive and Spring are
//! small ones of the slot's own (`fx_kinds`).
//!
//! Amount is the effect's depth and how much of it is heard: at 0 the
//! slot is a plain wire. A change of kind crossfades over 30 ms (the old
//! one out, the new one in), so it never clicks. Every effect exists from
//! `new`; one that is not chosen costs nothing, and a slot that has been
//! quiet for half a second skips its work until sound comes again.
//!
//! Freeze holds what it froze for as long as Amount is at the top (the
//! tail is then endless and the slot never idle); turning Amount down
//! lets the held spectrum go over a few seconds, and choosing another
//! kind (or Off) fades it out in 30 ms and empties it.
use crate::fx_kinds::{Drive, Lofi, Spring, Wow};
use crate::params::*;
use niruaudio::dsp::DenormalGuard;
use niruaudio::engines::dark::modules::{grain::GrainCloud, spectral::Spectral, Ctl, Module};
use niruaudio::engines::dark::util::SUB;
use niruaudio::engines::drone::fx::{FxParams, Tape};
use niruaudio::engines::modfx::fx::Fx as ModFx;
use niruaudio::engines::modfx::params as mf;
use niruaudio::plugin::Transport;

/// What an effect may follow besides its amount.
pub struct FxCtx {
    pub bpm: f64,
    /// The track's Motion and Texture macros, 0..1.
    pub motion: f32,
    pub texture: f32,
}

/// Crossfade length when the kind changes (seconds).
const FADE_S: f32 = 0.03;
/// Quiet time after which a slot rests (seconds).
const REST_S: f32 = 0.5;
/// Samples of a module's big buffers emptied per slice after it is left.
const CLEAR_BUDGET: usize = 8192;

pub struct FxSlot {
    sr: f32,
    tape: Box<Tape>,
    tape_wow: Box<Wow>,
    chorus: Box<ModFx>,
    chorus_v: Vec<f32>,
    lofi: Box<Lofi>,
    drive: Box<Drive>,
    spring: Box<Spring>,
    freeze: Box<Spectral>,
    grain: Box<GrainCloud>,
    /// Seconds of sound Freeze has heard since it was chosen: it holds
    /// for ever only once it has something to hold.
    fz_fed: f32,
    cur: usize,
    prev: usize,
    fade: u32,
    fade_len: u32,
    /// The smoothed amount of the current and the previous kind.
    amt: f32,
    amt_prev: f32,
    started: bool,
    quiet: u32,
    rest_len: u32,
    /// Samples of silent input, and the tail gate: once the input has
    /// been silent for longer than the effect's tail, what is left (far
    /// under -60 dB) fades out over a third of a second.
    silent_for: u32,
    gate: f32,
    /// A module being emptied after it was left (kind, position).
    clearing: Option<(usize, usize)>,
    dry_l: [f32; SUB],
    dry_r: [f32; SUB],
    wet_l: [f32; SUB],
    wet_r: [f32; SUB],
    old_l: [f32; SUB],
    old_r: [f32; SUB],
}

/// How much of the wet signal is heard for an amount (0 at 0).
fn wet_of(kind: usize, a: f32) -> f32 {
    match kind {
        FX_TAPE | FX_DRIVE => (a * 4.0).min(1.0),
        FX_CHORUS | FX_LOFI => (a * 3.0).min(1.0),
        FX_SPRING => 0.85 * a,
        FX_FREEZE => (a * 1.6).min(0.9),
        FX_GRAIN => (a * 1.5).min(0.9),
        _ => 0.0,
    }
}

impl FxSlot {
    pub fn new(sr: f32, seed: u32) -> Self {
        let sr = sr.max(8000.0);
        let mut chorus_v: Vec<f32> = mf::PARAMS.iter().map(|p| p.default).collect();
        chorus_v[mf::MODE] = mf::CHORUS as f32;
        chorus_v[mf::CHARACTER] = 1.0;
        chorus_v[mf::ORDER] = 1.0;
        chorus_v[mf::SYNC] = 0.0;
        chorus_v[mf::FEEDBACK] = 0.0;
        chorus_v[mf::SPREAD] = 70.0;
        chorus_v[mf::LOW_KEEP] = 140.0;
        chorus_v[mf::DRIVE] = 0.0;
        chorus_v[mf::OUTPUT] = 0.0;
        chorus_v[mf::MIX] = 100.0;
        FxSlot {
            sr,
            tape: Box::new(Tape::new(sr)),
            tape_wow: Box::new(Wow::new(sr, seed ^ 0x7a9e)),
            chorus: Box::new(ModFx::new(sr)),
            chorus_v,
            lofi: Box::new(Lofi::new(sr, seed ^ 0x10f1)),
            drive: Box::new(Drive::new(sr)),
            spring: Box::new(Spring::new(sr)),
            freeze: Box::new(Spectral::new_spread(sr, seed ^ 0x3d)),
            grain: Box::new(GrainCloud::new(sr, seed ^ 0x6b)),
            fz_fed: 0.0,
            cur: FX_OFF,
            prev: FX_OFF,
            fade: 0,
            fade_len: (FADE_S * sr) as u32,
            amt: 0.0,
            amt_prev: 0.0,
            started: false,
            quiet: u32::MAX / 2,
            rest_len: (REST_S * sr) as u32,
            silent_for: 0,
            gate: 1.0,
            clearing: None,
            dry_l: [0.0; SUB],
            dry_r: [0.0; SUB],
            wet_l: [0.0; SUB],
            wet_r: [0.0; SUB],
            old_l: [0.0; SUB],
            old_r: [0.0; SUB],
        }
    }

    fn reset_kind(&mut self, k: usize) {
        match k {
            FX_TAPE => {
                self.tape.restart();
                self.tape_wow.reset();
            }
            FX_CHORUS => self.chorus.reset(),
            FX_LOFI => self.lofi.reset(),
            FX_DRIVE => self.drive.reset(),
            FX_SPRING => self.spring.reset(),
            FX_FREEZE => {
                self.freeze.reset();
                self.fz_fed = 0.0;
            }
            FX_GRAIN => self.grain.reset(),
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        for k in 1..FX_TYPES.len() {
            self.reset_kind(k);
        }
        // Empty the big buffers of the spectral and grain modules now
        // (reset is not called on the audio thread's hot path).
        for k in [FX_FREEZE, FX_GRAIN] {
            let mut pos = 0;
            while !self.clear_kind(k, &mut pos, usize::MAX / 4) {}
        }
        self.fade = 0;
        self.prev = self.cur;
        self.started = false;
        self.quiet = u32::MAX / 2;
        self.silent_for = 0;
        self.gate = 1.0;
        self.clearing = None;
    }

    fn clear_kind(&mut self, k: usize, pos: &mut usize, budget: usize) -> bool {
        match k {
            FX_FREEZE => self.freeze.clear(pos, budget),
            FX_GRAIN => self.grain.clear(pos, budget),
            _ => true,
        }
    }

    /// Nothing rings inside (off, or quiet for half a second).
    pub fn idle(&self) -> bool {
        (self.cur == FX_OFF && self.fade == 0) || self.quiet >= self.rest_len
    }

    /// The longest tail of an effect kind (seconds; a frozen one is
    /// reported as a minute).
    pub fn tail_s(&self, kind: usize) -> f32 {
        let t = match kind {
            FX_TAPE => 0.01,
            FX_CHORUS => 0.06,
            FX_LOFI | FX_DRIVE => 0.01,
            FX_SPRING => self.spring.tail_s(),
            FX_FREEZE => self.freeze.tail(),
            FX_GRAIN => self.grain.tail(),
            _ => 0.0,
        };
        t.min(60.0)
    }

    /// The wet signal of `kind` in `l`, `r` (in place, at most SUB).
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, kind: usize, a: f32, ctx: &FxCtx, l: &mut [f32], r: &mut [f32]) {
        let (m, x) = (ctx.motion.clamp(0.0, 1.0), ctx.texture.clamp(0.0, 1.0));
        match kind {
            FX_TAPE => {
                let p = FxParams {
                    tape_drive: 0.15 + 0.65 * a,
                    tape_mix: 1.0,
                    tape_age: 0.0,
                    tape_wow: 0.0,
                    rv_size: 0.0,
                    rv_decay_s: 0.0,
                    rv_tone: 0.0,
                    rv_mix: 0.0,
                };
                self.tape.process(&p, l, r);
                self.tape_wow
                    .process(0.2 + 0.5 * a + 0.3 * m, 0.3 + 0.7 * x, l, r);
            }
            FX_CHORUS => {
                let v = &mut self.chorus_v;
                v[mf::RATE] = 0.12 + 0.55 * m;
                v[mf::DEPTH] = 25.0 + 55.0 * a;
                v[mf::TONE] = -35.0 - 45.0 * x;
                v[mf::MIX] = 50.0;
                let t = Transport {
                    tempo: ctx.bpm,
                    ..Default::default()
                };
                self.chorus.process(&self.chorus_v, &t, l, r);
            }
            FX_LOFI => self.lofi.process(a, m, x, l, r),
            FX_DRIVE => self.drive.process(a, x, l, r),
            FX_SPRING => self.spring.process(a, m, x, l, r),
            FX_FREEZE => {
                if l.iter().any(|x| x.abs() > 1e-4) {
                    self.fz_fed += l.len() as f32 / self.sr;
                }
                let want = (0.45 + 0.6 * a).min(1.0);
                let hold = if self.fz_fed < 0.75 {
                    want.min(0.85)
                } else {
                    want
                };
                let c = Ctl {
                    a: hold,
                    b: 0.1 + 0.45 * x,
                    c: 0.25 + 0.5 * m,
                    d: 0.3,
                    dark: 0.5,
                    tempo: None,
                    len: l.len(),
                };
                self.freeze.set(&c);
                self.freeze.process(l, r);
            }
            FX_GRAIN => {
                let c = Ctl {
                    a: 0.25 + 0.45 * x,
                    b: 0.25 + 0.6 * a,
                    c: 0.15 + 0.6 * m,
                    d: 0.0,
                    dark: 0.5,
                    tempo: None,
                    len: l.len(),
                };
                self.grain.set(&c);
                self.grain.process(l, r);
            }
            _ => {}
        }
    }

    /// Process a slice in place (at most `engine::CHUNK` samples).
    pub fn process(&mut self, kind: usize, amount: f32, ctx: &FxCtx, l: &mut [f32], r: &mut [f32]) {
        let kind = kind.min(FX_TYPES.len() - 1);
        let amount = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let n = l.len().min(r.len());
        if !self.started {
            self.started = true;
            self.cur = kind;
            self.prev = kind;
            self.amt = amount;
            self.amt_prev = amount;
        }
        // Empty a module that was left, a little at a time.
        if let Some((k, mut pos)) = self.clearing {
            let done = self.clear_kind(k, &mut pos, CLEAR_BUDGET);
            self.clearing = if done { None } else { Some((k, pos)) };
        }
        // A new kind once the last change has faded.
        if kind != self.cur && self.fade == 0 {
            self.prev = self.cur;
            self.amt_prev = self.amt;
            self.cur = kind;
            self.reset_kind(kind);
            // Chosen again before it was emptied: empty the rest now (a
            // memset of a few megabytes at most, once).
            if let Some((k, mut pos)) = self.clearing {
                if k == kind {
                    while !self.clear_kind(k, &mut pos, usize::MAX / 4) {}
                    self.clearing = None;
                }
            }
            self.amt = amount;
            self.fade = self.fade_len.max(1);
            self.quiet = 0;
        }
        if self.cur == FX_OFF && self.fade == 0 {
            return;
        }
        // Rest while silence goes in and nothing comes out.
        let silent_in = l[..n].iter().chain(r[..n].iter()).all(|x| x.abs() < 1e-7);
        if silent_in && self.quiet >= self.rest_len && self.fade == 0 {
            self.amt = amount;
            return;
        }
        let _guard = DenormalGuard::new();
        if silent_in {
            self.silent_for = self.silent_for.saturating_add(n as u32);
        } else {
            self.silent_for = 0;
        }
        let tail = self.tail_s(self.cur);
        let gate_to = if tail < 59.0 && self.silent_for as f32 > (tail + 0.05) * self.sr {
            0.0
        } else {
            1.0
        };
        let gate_k = if gate_to < self.gate {
            1.0 - (-1.0 / (0.3 * self.sr)).exp()
        } else {
            1.0 - (-1.0 / (0.005 * self.sr)).exp()
        };
        let k = 1.0 - (-(SUB as f32) / (0.02 * self.sr)).exp();
        let mut at = 0;
        let mut loud = false;
        while at < n {
            let len = (n - at).min(SUB);
            let a0 = self.amt;
            self.amt += (amount - self.amt) * k;
            if (self.amt - amount).abs() < 1e-5 {
                self.amt = amount;
            }
            let a1 = self.amt;
            let (cur, prev, fade0) = (self.cur, self.prev, self.fade);
            self.dry_l[..len].copy_from_slice(&l[at..at + len]);
            self.dry_r[..len].copy_from_slice(&r[at..at + len]);
            self.wet_l[..len].copy_from_slice(&l[at..at + len]);
            self.wet_r[..len].copy_from_slice(&r[at..at + len]);
            let mut wl = std::mem::take(&mut self.wet_l);
            let mut wr = std::mem::take(&mut self.wet_r);
            if cur != FX_OFF {
                self.run(cur, a1, ctx, &mut wl[..len], &mut wr[..len]);
            }
            let mut ol = std::mem::take(&mut self.old_l);
            let mut or = std::mem::take(&mut self.old_r);
            if fade0 > 0 && prev != FX_OFF {
                ol[..len].copy_from_slice(&self.dry_l[..len]);
                or[..len].copy_from_slice(&self.dry_r[..len]);
                let ap = self.amt_prev;
                self.run(prev, ap, ctx, &mut ol[..len], &mut or[..len]);
            }
            let w_prev = wet_of(prev, self.amt_prev);
            for i in 0..len {
                let t = (i + 1) as f32 / len as f32;
                let w = wet_of(cur, a0 + (a1 - a0) * t);
                let (dl, dr) = (self.dry_l[i], self.dry_r[i]);
                let mut yl = dl + (wl[i] - dl) * w;
                let mut yr = dr + (wr[i] - dr) * w;
                if fade0 > 0 {
                    let left = (fade0.saturating_sub(i as u32) as f32
                        / self.fade_len.max(1) as f32)
                        .clamp(0.0, 1.0);
                    let (pl, pr) = if prev == FX_OFF {
                        (dl, dr)
                    } else {
                        (dl + (ol[i] - dl) * w_prev, dr + (or[i] - dr) * w_prev)
                    };
                    yl = yl * (1.0 - left) + pl * left;
                    yr = yr * (1.0 - left) + pr * left;
                }
                self.gate += (gate_to - self.gate) * gate_k;
                yl = dl + (yl - dl) * self.gate;
                yr = dr + (yr - dr) * self.gate;
                if !yl.is_finite() || !yr.is_finite() {
                    yl = 0.0;
                    yr = 0.0;
                }
                if (yl - dl).abs() > 1e-5
                    || (yr - dr).abs() > 1e-5
                    || dl.abs() > 1e-7
                    || dr.abs() > 1e-7
                {
                    loud = true;
                }
                l[at + i] = yl;
                r[at + i] = yr;
            }
            self.wet_l = wl;
            self.wet_r = wr;
            self.old_l = ol;
            self.old_r = or;
            let was = self.fade;
            self.fade = fade0.saturating_sub(len as u32);
            if was > 0 && self.fade == 0 && prev != FX_OFF && prev != self.cur {
                // The old kind is gone: empty its big buffers by and by.
                self.reset_kind(prev);
                self.clearing = Some((prev, 0));
            }
            at += len;
        }
        if loud {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n as u32);
        }
    }
}
