//! The mastering chain: the macros turned into settings, and the blocks
//! run in order. The same chain runs in the plugin (real time), in the
//! app's playback and in offline renders.
//!
//! ```text
//! in -> input gain (Auto input + Input + track trim)
//!    -> DC block -> tone EQ (or the linear phase FIR, offline)
//!    -> M/S EQ (0.15, off by default; minimum phase everywhere)
//!    -> dynamic EQ (Clarity: mud and harshness; de-ess, on both
//!       channels, the mid or the side)
//!    -> multiband -> glue -> punch (0.15, off by default)
//!    -> warmth -> tape -> stereo
//!    -> drive (Auto drive + Drive) -> soft clip -> true-peak limiter
//!    -> preview (CD dither, tape duplication, platform level, codec band)
//! ```
//!
//! Everything before the drive is the "pre" part, everything from the
//! drive on the "post" part: the offline level solver runs the pre part
//! once and only the post part for each level it tries.
use crate::blocks::*;
use crate::filters::{coef, Coefs, Fade, Section, Smooth};
use crate::limiter::Limiter;
use crate::params::*;
use niruaudio::dsp::db_to_gain;

/// Per track adjustments of an album (the app's track chain).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackTone {
    pub trim_db: f32,
    pub tilt_db: f32,
    pub low_db: f32,
    pub air_db: f32,
    /// The album's reference match (app only; zero in the plugin).
    pub match_db: [f32; crate::blocks::MATCH_BANDS],
}

/// Which deliverable the chain is voiced for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// Digital, CD and the plain master.
    #[default]
    Master,
    /// Vinyl pre-master: mono lows (at least 150 Hz), more de-essing,
    /// a gentler top, no soft clip, limiter only as a safety.
    Vinyl,
    /// Tape duplication master: more headroom, no soft clip.
    Tape,
}

/// The highest loudness a vinyl or tape master is driven to.
pub const VINYL_MAX_LUFS: f32 = -13.0;
pub const TAPE_MAX_LUFS: f32 = -14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub input_db: f32,
    pub drive_db: f32,
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub clip: f32,
    pub limiter: bool,
    /// The limiter's character (`LIM_CHARACTERS`) and look-ahead (ms).
    pub lim_character: usize,
    pub lookahead_ms: f32,
    pub dc: bool,
    pub linear: bool,
    pub tone: ToneSettings,
    /// The M/S EQ (0.15; off by default).
    pub ms: MsSettings,
    pub dynamics: DynSettings,
    pub mb: MbSettings,
    pub glue: GlueSettings,
    /// Punch after the glue (0.15; 0 is off).
    pub punch: PunchSettings,
    pub warmth: WarmthSettings,
    pub tape: TapeSettings,
    pub stereo: StereoSettings,
    pub target_lufs: f32,
}

impl Settings {
    /// The settings for parameter values, a profile and a track's tone.
    /// `auto_in` and `auto_drive` are the automatic levels (0 in Manual).
    pub fn new(
        v: &[f32],
        profile: Profile,
        track: &TrackTone,
        auto_in: f32,
        auto_drive: f32,
    ) -> Self {
        let get = |i: usize| v.get(i).copied().unwrap_or(PARAMS[i].default);
        // A stage's ON switch (0.15): off takes the stage out as if its
        // amount were zero (the same crossfades, the same delay).
        let on = |i: usize| get(i) >= 0.5;
        // A setting with "Auto" at its minimum: None there.
        let auto = |i: usize| {
            let x = get(i);
            if x <= PARAMS[i].min + 1e-4 * (PARAMS[i].max - PARAMS[i].min) {
                None
            } else {
                Some(x)
            }
        };
        let weight = get(WEIGHT) / 100.0;
        let warmth = if on(COLOUR_ON) {
            get(WARMTH) / 100.0
        } else {
            0.0
        };
        let air = get(AIR) / 100.0;
        let glue = get(GLUE) / 100.0;
        let width = get(WIDTH) / 100.0;
        let clarity = get(CLARITY) / 100.0;
        let tape = if on(TAPE_ON) { get(TAPE) / 100.0 } else { 0.0 };
        let manual = get(LEVEL_MODE) >= 0.5;
        let (auto_in, auto_drive) = if manual {
            (0.0, 0.0)
        } else {
            (auto_in, auto_drive)
        };
        // Weight: a low shelf, a little dip above it to keep it clear, a
        // firmer low band; leaner raises the low cut.
        let mut lowcut = get(LOWCUT);
        if weight < 0.0 {
            lowcut = lowcut.max(20.0 - 30.0 * weight);
        }
        let low_db = 3.5 * weight + get(LOW_GAIN) + track.low_db;
        let dip_db = -weight.max(0.0);
        // Warmth: harmonics, a transformer bloom and a softer top.
        let kind = get(WARMTH_KIND).round() as usize;
        let bloom_db = if kind == 2 {
            1.2 * warmth
        } else {
            0.4 * warmth
        };
        let soft_top_db = -1.2 * warmth - 0.6 * tape;
        let mut high_db = 3.5 * air + get(HIGH_GAIN) + track.air_db;
        let mut deess = get(DEESS) / 100.0 + 0.35 * air.max(0.0);
        let mut mono = get(MONO_BELOW);
        let mut clip = get(CLIP) / 100.0;
        let mut ceiling = get(CEILING);
        let mut target = get(LOUDNESS);
        let mut drive = auto_drive + get(DRIVE);
        match profile {
            Profile::Master => {}
            Profile::Vinyl => {
                mono = mono.max(150.0);
                deess = (deess + 0.3).min(1.0);
                high_db = high_db.min(1.5);
                clip = 0.0;
                ceiling = ceiling.min(-1.0);
                if target > VINYL_MAX_LUFS {
                    drive -= target - VINYL_MAX_LUFS;
                    target = VINYL_MAX_LUFS;
                }
            }
            Profile::Tape => {
                clip = 0.0;
                ceiling = ceiling.min(-3.0);
                if target > TAPE_MAX_LUFS {
                    drive -= target - TAPE_MAX_LUFS;
                    target = TAPE_MAX_LUFS;
                }
            }
        }
        let side = if width >= 0.0 {
            1.0 + 0.6 * width
        } else {
            1.0 + 0.5 * width
        };
        let ms_band = |b: usize| MsBand {
            low_freq: get(b + M_LOW_HZ),
            low_db: get(b + M_LOW),
            bell_freq: get(b + M_BELL_HZ),
            bell_db: get(b + M_BELL),
            high_freq: get(b + M_HIGH_HZ),
            high_db: get(b + M_HIGH),
        };
        let glue_on = glue > 0.001 && on(GLUE_ON);
        let width_on = on(WIDTH_ON);
        let dyn_on = on(DYN_ON);
        let mb_on = on(MB_ON);
        let mut s = Settings {
            input_db: auto_in + get(INPUT) + track.trim_db,
            drive_db: drive,
            ceiling_db: ceiling,
            release_ms: get(LIM_RELEASE),
            clip,
            limiter: true,
            lim_character: (get(LIM_CHARACTER).round() as usize).min(3),
            lookahead_ms: get(LIM_LOOKAHEAD),
            dc: get(DC_BLOCK) >= 0.5,
            linear: get(EQ_PHASE) >= 0.5,
            tone: ToneSettings {
                lowcut,
                low_freq: get(LOW_FREQ),
                low_db,
                dip_db,
                mid_freq: get(MID_FREQ),
                mid_db: get(MID_GAIN),
                mid_q: get(MID_Q),
                high_freq: get(HIGH_FREQ),
                high_db,
                tilt_db: get(TILT) + track.tilt_db - 0.6 * warmth,
                bloom_db,
                soft_top_db,
                match_db: track.match_db,
            },
            ms: MsSettings {
                on: on(MS_ON),
                mid: ms_band(MS_MID),
                side: ms_band(MS_SIDE),
                side_cut: if get(SIDE_CUT) > 10.5 {
                    get(SIDE_CUT)
                } else {
                    0.0
                },
            },
            dynamics: DynSettings {
                mud_freq: get(MUD_FREQ),
                mud_depth: 4.0 * clarity,
                mud_static: 0.3,
                res_freq: get(RES_FREQ),
                res_depth: 3.5 * clarity,
                deess_freq: get(DEESS_FREQ),
                deess_depth: 6.0 * deess,
                deess_mode: (get(DEESS_MODE).round() as usize).min(2),
            },
            mb: MbSettings {
                amount: [
                    (get(MB_AMOUNT) / 100.0 + 0.35 * weight.max(0.0) + 0.2 * glue).min(1.0),
                    (get(MB_AMOUNT) / 100.0 + 0.1 * glue).min(1.0),
                    (get(MB_AMOUNT) / 100.0 + 0.25 * clarity + 0.1 * glue).min(1.0),
                ],
                xlow: get(MB_XLOW),
                xhigh: get(MB_XHIGH),
                thr: MB_BANDS.map(|b| auto(b + B_THR)),
                ratio: MB_BANDS.map(|b| auto(b + B_RATIO)),
                attack_ms: MB_BANDS.map(|b| auto(b + B_ATTACK)),
                release_ms: MB_BANDS.map(|b| auto(b + B_RELEASE)),
                gain_db: MB_BANDS.map(|b| get(b + B_GAIN)),
            },
            glue: GlueSettings {
                amount: if glue_on { glue } else { 0.0 },
                ratio: GLUE_RATIO_VALUES[(get(GLUE_RATIO).round() as usize).min(3)],
                attack_ms: get(GLUE_ATTACK),
                release_ms: GLUE_RELEASE_MS[(get(GLUE_RELEASE).round() as usize).min(4)],
                mix: get(GLUE_MIX) / 100.0,
            },
            punch: PunchSettings {
                amount: get(PUNCH) / 100.0,
                speed: (get(PUNCH_SPEED).round() as usize).min(2),
            },
            warmth: WarmthSettings {
                amount: warmth,
                kind: kind.min(2),
            },
            tape: TapeSettings {
                amount: tape,
                speed: (get(TAPE_SPEED).round() as usize).min(3),
                formula: (get(TAPE_FORMULA).round() as usize).min(4),
                wow: get(TAPE_WOW) / 100.0,
                hiss_db: if get(TAPE_HISS) > -89.5 {
                    Some(get(TAPE_HISS))
                } else {
                    None
                },
            },
            stereo: StereoSettings {
                side,
                mono_below: if mono > 20.5 { mono } else { 0.0 },
                side_air_db: get(SIDE_AIR),
            },
            target_lufs: target,
        };
        if !on(EQ_ON) {
            s.tone = ToneSettings::default();
        }
        if !dyn_on {
            s.dynamics.mud_depth = 0.0;
            s.dynamics.res_depth = 0.0;
            s.dynamics.deess_depth = 0.0;
        }
        if !mb_on {
            s.mb = MbSettings {
                amount: [0.0; 3],
                xlow: s.mb.xlow,
                xhigh: s.mb.xhigh,
                ..Default::default()
            };
        }
        if !width_on {
            s.stereo.side = 1.0;
            s.stereo.side_air_db = 0.0;
            // The vinyl profile's mono lows are a cutting rule, not width.
            s.stereo.mono_below = if profile == Profile::Vinyl { mono } else { 0.0 };
        }
        if !on(CLIP_ON) {
            s.clip = 0.0;
        }
        s.limiter = on(LIMITER_ON);
        s
    }
}

/// The preview stage (real time listening only).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewSettings {
    pub mode: usize,
    /// Gain for the streaming preview (dB), worked out by the caller from
    /// the measured loudness.
    pub stream_gain_db: f32,
    /// Dither for the CD preview (0 TPDF, 1 shaped).
    pub shaped: bool,
    /// The noise shaping curve (`params::DITHER_SHAPES`, 0.15).
    pub curve: usize,
}

pub struct Chain {
    sr: f32,
    in_gain: Smooth,
    dc: DcBlock,
    tone: ToneEq,
    ms_eq: MsEq,
    dyn_eq: DynEq,
    mb: Multiband,
    glue: Glue,
    punch: Punch,
    warmth: Warmth,
    tape: Tape,
    stereo: Stereo,
    drive: Smooth,
    clip: SoftClip,
    pub limiter: Limiter,
    /// The tone EQ runs outside (a linear phase FIR in an offline render).
    pub external_eq: bool,
    /// The band soloed for listening (`listen`; the real-time engine sets
    /// it, renders never do).
    pub solo: u32,
    // Preview.
    pv_tape: Tape,
    pv_band: [[Section; 2]; 2],
    pv_gain: Smooth,
    pv_fade: [Fade; 4],
    dither: crate::dither::Dither,
    // Work buffers.
    bl: Vec<f64>,
    br: Vec<f64>,
    prepared: bool,
}

/// The largest block `process` takes at once (longer ones are split).
pub const MAX_BLOCK: usize = 1024;

impl Chain {
    pub fn new(sr: f32) -> Self {
        let lp = Coefs::low_pass(sr, (19500.0f32).min(sr * 0.45), 0.54);
        let lp2 = Coefs::low_pass(sr, (19500.0f32).min(sr * 0.45), 1.31);
        let g = coef(sr, 20.0);
        Chain {
            sr,
            in_gain: Smooth::new(1.0, g),
            dc: DcBlock::new(sr),
            tone: ToneEq::new(sr),
            ms_eq: MsEq::new(sr),
            dyn_eq: DynEq::new(sr),
            mb: Multiband::new(sr),
            glue: Glue::new(sr),
            punch: Punch::new(sr),
            warmth: Warmth::new(sr),
            tape: Tape::new(sr),
            stereo: Stereo::new(sr),
            drive: Smooth::new(1.0, g),
            clip: SoftClip::new(sr),
            limiter: Limiter::new(sr),
            external_eq: false,
            solo: crate::solo::NONE,
            pv_tape: Tape::new(sr),
            pv_band: [[Section::new(lp), Section::new(lp2)]; 2],
            pv_gain: Smooth::new(1.0, coef(sr, 200.0)),
            pv_fade: [
                Fade::new(0.0, sr, 30.0),
                Fade::new(0.0, sr, 30.0),
                Fade::new(0.0, sr, 30.0),
                Fade::new(0.0, sr, 30.0),
            ],
            dither: crate::dither::Dither::new(16, crate::dither::DitherKind::Tpdf, 0x51ed_270b),
            bl: vec![0.0; MAX_BLOCK],
            br: vec![0.0; MAX_BLOCK],
            prepared: false,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// The chain's delay in samples: the tape line, the limiter's
    /// look-ahead and the three linear phase oversamplers (warmth, tape,
    /// soft clip).
    pub fn latency(&self) -> usize {
        self.tape.latency() + self.limiter.latency() + 3 * crate::os::DELAY
    }

    pub fn reset(&mut self) {
        self.dc.reset();
        self.tone.reset();
        self.ms_eq.reset();
        self.dyn_eq.reset();
        self.mb.reset();
        self.glue.reset();
        self.punch.reset();
        self.warmth.reset();
        self.tape.reset();
        self.stereo.reset();
        self.clip.reset();
        self.limiter.reset();
        self.pv_tape.reset();
        for ch in self.pv_band.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
    }

    /// Settle every smoothed setting at once (before a render, after a reset).
    pub fn prepare(&mut self, s: &Settings) {
        self.in_gain.v = db_to_gain(s.input_db);
        self.drive.v = db_to_gain(s.drive_db);
        self.tone.jump(&s.tone);
        self.ms_eq.jump(&s.ms);
        self.mb.jump(&s.mb);
        self.glue.jump(&s.glue);
        self.punch.jump(&s.punch);
        self.warmth.jump(&s.warmth);
        self.tape.jump(&s.tape);
        self.stereo.jump(&s.stereo);
        self.clip.jump(s.clip);
        self.limiter
            .set(s.limiter, 0.0, s.ceiling_db, s.release_ms, true);
        self.limiter_shape(s);
        self.limiter.jump();
        self.prepared = true;
    }

    /// The limiter's character and look-ahead.
    fn limiter_shape(&mut self, s: &Settings) {
        let (scale, rel) = LIM_SHAPES[s.lim_character.min(3)];
        let max = self.limiter.max_ramp();
        let ramp = if s.lookahead_ms >= LOOKAHEAD_MAX_MS && scale == 1.0 {
            max
        } else {
            let full = s.lookahead_ms.min(LOOKAHEAD_MAX_MS) / LOOKAHEAD_MAX_MS;
            ((max as f32) * full * scale).round() as usize
        };
        self.limiter.set_shape(ramp, rel);
    }

    /// Everything up to the drive, in place (f32 in and out).
    pub fn process_pre(&mut self, s: &Settings, l: &mut [f32], r: &mut [f32]) {
        if !self.prepared {
            self.prepare(s);
        }
        for (cl, cr) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            let n = cl.len();
            let gt = db_to_gain(s.input_db);
            for i in 0..n {
                let g = self.in_gain.next(gt) as f64;
                // A NaN or inf coming in is silence (it would poison every
                // filter state after it).
                let fin = |v: f32| if v.is_finite() { v as f64 } else { 0.0 };
                let (a, b) = self.dc.tick(s.dc, fin(cl[i]) * g, fin(cr[i]) * g);
                self.bl[i] = a;
                self.br[i] = b;
            }
            let (bl, br) = (&mut self.bl[..n], &mut self.br[..n]);
            if !self.external_eq {
                self.tone.update(&s.tone);
                for i in 0..n {
                    let (a, b) = self.tone.tick(bl[i], br[i]);
                    bl[i] = a;
                    br[i] = b;
                }
            }
            self.ms_eq.process(&s.ms, bl, br);
            self.dyn_eq.process(&s.dynamics, bl, br);
            self.mb
                .process(&s.mb, crate::solo::mb_band(self.solo), bl, br);
            self.glue.process(&s.glue, bl, br);
            self.punch.process(&s.punch, bl, br);
            self.warmth.process(&s.warmth, bl, br);
            self.tape.process(&s.tape, bl, br);
            self.stereo.process(&s.stereo, bl, br);
            let mut bad = false;
            for i in 0..n {
                cl[i] = bl[i] as f32;
                cr[i] = br[i] as f32;
                bad |= !(cl[i].is_finite() && cr[i].is_finite());
            }
            if bad {
                // A stage blew up (it should never): silence the chunk and
                // start the stages again rather than ring NaN for ever.
                cl.fill(0.0);
                cr.fill(0.0);
                self.reset();
            }
        }
    }

    /// Drive, soft clip and the limiter, in place. `drive_db` is the total
    /// drive (the solver tries several).
    pub fn process_post(&mut self, s: &Settings, drive_db: f32, l: &mut [f32], r: &mut [f32]) {
        let ceiling = db_to_gain(s.ceiling_db);
        let dt = db_to_gain(drive_db);
        for (cl, cr) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            for i in 0..cl.len() {
                let g = self.drive.next(dt);
                cl[i] *= g;
                cr[i] *= g;
            }
            for v in cl.iter_mut().chain(cr.iter_mut()) {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
            self.clip.process(s.clip, ceiling, cl, cr);
            self.limiter
                .set(s.limiter, 0.0, s.ceiling_db, s.release_ms, true);
            self.limiter_shape(s);
            for i in 0..cl.len() {
                let (a, b) = self.limiter.tick(cl[i], cr[i]);
                cl[i] = a;
                cr[i] = b;
            }
            if !s.limiter {
                // The limiter is switched off: only full scale is held
                // (it protects ears and speakers, not the ceiling).
                for i in 0..cl.len() {
                    cl[i] = cl[i].clamp(-1.0, 1.0);
                    cr[i] = cr[i].clamp(-1.0, 1.0);
                }
            }
        }
    }

    /// The whole chain in place.
    pub fn process(&mut self, s: &Settings, l: &mut [f32], r: &mut [f32]) {
        for (cl, cr) in l.chunks_mut(MAX_BLOCK).zip(r.chunks_mut(MAX_BLOCK)) {
            self.process_pre(s, cl, cr);
            self.process_post(s, s.drive_db, cl, cr);
        }
    }

    /// The listening preview after the master (real time only).
    pub fn process_preview(&mut self, p: &PreviewSettings, l: &mut [f32], r: &mut [f32]) {
        if p.mode == PREVIEW_OFF && self.pv_fade.iter().all(|f| f.v <= 0.0) {
            return;
        }
        let tape = TapeSettings {
            amount: 0.45,
            speed: 0,
            formula: 0,
            wow: 0.6,
            hiss_db: Some(-72.0),
        };
        let gain_t = if p.mode == PREVIEW_STREAM {
            db_to_gain(p.stream_gain_db)
        } else {
            1.0
        };
        for (cl, cr) in l.chunks_mut(MAX_BLOCK).zip(r.chunks_mut(MAX_BLOCK)) {
            let n = cl.len();
            // Tape duplication: a cassette after the master.
            if p.mode == PREVIEW_TAPE || self.pv_fade[1].v > 0.0 {
                let (bl, br) = (&mut self.bl[..n], &mut self.br[..n]);
                for i in 0..n {
                    bl[i] = cl[i] as f64;
                    br[i] = cr[i] as f64;
                }
                for (a, b) in bl.chunks_mut(CHUNK).zip(br.chunks_mut(CHUNK)) {
                    self.pv_tape.process(&tape, a, b);
                }
                for i in 0..n {
                    let f = self.pv_fade[1].next(if p.mode == PREVIEW_TAPE { 1.0 } else { 0.0 });
                    cl[i] += (bl[i] as f32 - cl[i]) * f;
                    cr[i] += (br[i] as f32 - cr[i]) * f;
                }
            }
            for i in 0..n {
                // Streaming: the platform's level.
                let g = self.pv_gain.next(gain_t);
                let (mut a, mut b) = (cl[i] * g, cr[i] * g);
                // Codec: the band an encoder keeps (an approximation;
                // the app renders the real codec).
                let fc = self.pv_fade[3].next(if p.mode == PREVIEW_CODEC { 1.0 } else { 0.0 });
                if fc > 0.0 {
                    let x = crate::filters::cascade(&mut self.pv_band[0], a as f64) as f32;
                    let y = crate::filters::cascade(&mut self.pv_band[1], b as f64) as f32;
                    a += (x - a) * fc;
                    b += (y - b) * fc;
                }
                // CD: 16-bit dither (the rate stays the session's).
                let fd = self.pv_fade[0].next(if p.mode == PREVIEW_CD { 1.0 } else { 0.0 });
                if fd > 0.0 {
                    let kind = if p.shaped {
                        crate::dither::DitherKind::shaped(p.curve)
                    } else {
                        crate::dither::DitherKind::Tpdf
                    };
                    self.dither.set_kind(kind);
                    let (x, y) = self.dither.tick(a, b);
                    if fd >= 1.0 {
                        a = x;
                        b = y;
                    } else {
                        a += (x - a) * fd;
                        b += (y - b) * fd;
                    }
                }
                cl[i] = a;
                cr[i] = b;
            }
        }
    }

    /// Gain reduction the blocks did since the last call (dB): dynamic EQ
    /// (mud, harsh, ess), multiband (low, mid, high), glue, limiter.
    pub fn take_reduction(&mut self) -> [f32; 8] {
        let d = self.dyn_eq.peak_gr;
        let m = self.mb.peak_gr;
        let out = [
            d[0],
            d[1],
            d[2],
            m[0],
            m[1],
            m[2],
            self.glue.peak_gr,
            self.limiter.peak_gr,
        ];
        self.dyn_eq.peak_gr = [0.0; 3];
        self.mb.peak_gr = [0.0; 3];
        self.glue.peak_gr = 0.0;
        self.limiter.peak_gr = 0.0;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise_mix(sr: f32, secs: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (sr * secs) as usize;
        let mut nz = niruaudio::dsp::Noise::new(7);
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr;
            let kick = (std::f32::consts::TAU * 55.0 * t).sin() * (-(t % 0.5) * 12.0).exp();
            let a = 0.25 * kick + 0.05 * nz.next();
            let b = 0.25 * kick + 0.05 * nz.next();
            l.push(a);
            r.push(b);
        }
        (l, r)
    }

    #[test]
    fn neutral_settings_are_a_pure_delay() {
        let sr = 48000.0;
        let v = defaults();
        let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
        let mut c = Chain::new(sr);
        c.prepare(&s);
        let n = 48000;
        let mut l = vec![0.0f32; n];
        l[1000] = 0.5;
        let mut r = l.clone();
        c.process(&s, &mut l, &mut r);
        let (pos, peak) =
            l.iter().enumerate().fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            );
        assert_eq!(pos - 1000, c.latency(), "peak {peak}");
    }

    #[test]
    fn a_nan_in_the_input_is_silenced_and_the_chain_recovers() {
        let sr = 48000.0;
        let mut v = defaults();
        for m in MACROS {
            v[m] = if PARAMS[m].min < 0.0 { 40.0 } else { 50.0 };
        }
        let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 6.0);
        let mut c = Chain::new(sr);
        let (mut l, mut r) = noise_mix(sr, 2.0);
        l[12345] = f32::NAN;
        r[20000] = f32::INFINITY;
        c.process(&s, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        // Music still comes out after it.
        let tail = &l[l.len() - 4800..];
        assert!(tail.iter().map(|v| v * v).sum::<f32>() > 1e-3);
    }

    #[test]
    fn limiter_holds_the_ceiling_with_everything_on() {
        let sr = 48000.0;
        let mut v = defaults();
        for m in MACROS {
            v[m] = if PARAMS[m].min < 0.0 { 60.0 } else { 70.0 };
        }
        v[LOUDNESS] = -8.0;
        v[CLIP] = 50.0;
        let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 12.0);
        let mut c = Chain::new(sr);
        let (mut l, mut r) = noise_mix(sr, 4.0);
        c.process(&s, &mut l, &mut r);
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= db_to_gain(-1.0) * 1.001, "{peak}");
        assert!(l.iter().all(|v| v.is_finite()));
    }

    /// Weight swept through zero takes the low cut out (below zero it
    /// raises it): the cut fades out instead of stepping to flat, which
    /// left a click 40 dB over the music (the audio gate's sweep).
    #[test]
    fn weight_sweep_through_zero_does_not_click() {
        let sr = 48000.0f32;
        let n = 96000usize;
        let sig: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / sr as f64;
                (0.25 * (std::f64::consts::TAU * 110.0 * t).sin()
                    + 0.06 * (std::f64::consts::TAU * 1500.0 * t).sin()) as f32
            })
            .collect();
        let d2 = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[0] as f64 - 2.0 * w[1] as f64 + w[2] as f64).abs())
                .fold(0.0f64, f64::max)
        };
        let (a, b) = (24000usize, 84000usize);
        let render = |weight: &dyn Fn(usize) -> f32| {
            let (mut l, mut r) = (sig.clone(), sig.clone());
            let mut ch = Chain::new(sr);
            let mut v = crate::params::defaults();
            let mut t = 0;
            while t < n {
                v[WEIGHT] = weight(t);
                let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
                let e = (t + 32).min(n);
                ch.process(&s, &mut l[t..e], &mut r[t..e]);
                t = e;
            }
            d2(&l[a..b])
        };
        let mut reference = 0.0f64;
        for w in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            reference = reference.max(render(&|_| w));
        }
        let half = (b - a) / 2;
        let swept = render(&|t| {
            if t < a || t >= b {
                -100.0
            } else if t < a + half {
                -100.0 + 200.0 * (t - a) as f32 / half as f32
            } else {
                100.0 - 200.0 * (t - a - half) as f32 / half as f32
            }
        });
        let over = 20.0 * (swept / reference).log10();
        assert!(over < 9.0, "{over:.1} dB over the static settings");
    }
}
