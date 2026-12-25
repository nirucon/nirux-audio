//! The loop and its erosion.
//!
//! A capture records the input into the loop (at the next bar line when
//! the loop is measured in bars), seals the seam with a short crossfade
//! and plays it from there on, pass after pass. Every pass reads the loop
//! through the worn medium: the read head wobbles (wow, flutter, drift)
//! and sinks in pitch over the pass (the delay grows, and resets under a
//! crossfade at the splice), the oxide flakes at fixed spots that grow
//! with the decay, the highs and the level go, the medium saturates, the
//! noise floor rises against the loop's own level, the stereo falls
//! together, the wound layers print through as an echo of the loop, and
//! at the end what is left smears into a ghost.
//!
//! The decay is one number, 0 (as captured) to 1 (a ghost). It moves on
//! its own over minutes or passes, or stands where the Decay parameter
//! puts it (Manual), so a song can scrub it. Wear is a function of the
//! decay and the loop's position, never a stored state, so it can go back
//! (Rewind, Reset). Print writes the worn sound back into the loop as it
//! plays: real generation loss that compounds and can only be undone by
//! Reset, which restores the original capture.
//!
//! Everything slow is updated every `CTL` samples counted from the start
//! of the sound (not from block borders), so a render repeats exactly
//! whatever the host's block size. Buffers are made in `new`; nothing on
//! the audio thread allocates, frees or locks (the keeper thread hands
//! over loops with `try_lock` and takes the old buffers back).
use crate::keep::{Link, Restore, Snap, WAVE};
use crate::params::*;
use crate::wear::{flake_gain, flakes, Character, Flake, CHARACTERS, MAX_FLAKES};
use niruaudio::dsp::{db_to_gain, Biquad, Shape};
use niruaudio::plugin::Transport;
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The longest loop (seconds; at rates above 96 kHz the longest loop is
/// as many frames as 32 s at 96 kHz).
pub const MAX_S: f32 = 32.0;
/// The crossfade that seals a captured loop's seam.
pub const SEAM_S: f32 = 0.015;
/// The crossfade at the splice, where the sagging head jumps back.
pub const SPLICE_S: f32 = 0.04;
/// The shortest loop.
pub const MIN_S: f32 = 0.1;
/// Control rate: slow values move every this many samples.
pub const CTL: usize = 32;

/// The loop's buffers: the working loop (what plays and what Print and
/// Overdub write) and the original capture (what Reset brings back).
pub struct Tape {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub ol: Vec<f32>,
    pub or: Vec<f32>,
}

impl Tape {
    pub fn frames_for(sr: f32) -> usize {
        (MAX_S * sr.min(96000.0)) as usize + (SEAM_S * sr) as usize + 16
    }

    pub fn new(sr: f32) -> Box<Tape> {
        let n = Self::frames_for(sr);
        Box::new(Tape {
            l: vec![0.0; n],
            r: vec![0.0; n],
            ol: vec![0.0; n],
            or: vec![0.0; n],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Empty = 0,
    /// Waiting for the bar line.
    Armed = 1,
    Recording = 2,
    Playing = 3,
}

/// What the editor shows (scope slots).
pub mod scope {
    use crate::keep::WAVE;
    pub const PHASE: usize = 0;
    /// The playhead, 0..1 of the loop.
    pub const HEAD: usize = 1;
    pub const LEN_S: usize = 2;
    pub const PASS: usize = 3;
    /// The decay that plays (0..1) and where it moves by itself.
    pub const DECAY: usize = 4;
    pub const PROGRESS: usize = 5;
    /// How far a recording is (0..1).
    pub const REC: usize = 6;
    pub const SEED: usize = 7;
    /// 1 while the loop runs (transport), else 0.
    pub const RUN: usize = 8;
    /// Seconds left to a ghost at the current rate (0: not moving).
    pub const LEFT_S: usize = 9;
    pub const PRINTED: usize = 10;
    pub const CHAR: usize = 11;
    /// The level that plays now against the captured one (dB).
    pub const LEVEL_DB: usize = 12;
    /// Peaks of the original capture and of the last pass, per column.
    pub const ORIG: usize = 16;
    pub const WAVE_NOW: usize = ORIG + WAVE;
    pub const END: usize = WAVE_NOW + WAVE;
}

/// Data words saved with the project (besides the loop's audio).
pub mod data {
    /// The moving part of the decay (f32 bits).
    pub const PROGRESS: usize = 0;
    pub const PASSES: usize = 1;
    /// The flake map's seed.
    pub const SEED: usize = 2;
    /// Where the loop sits on the song's grid (beats, f32 bits), and 1 in
    /// `SYNCED` when it does.
    pub const ANCHOR: usize = 3;
    pub const SYNCED: usize = 4;
    pub const LEN: usize = 5;
    pub const COUNT: usize = 8;
}

/// A four-stage allpass diffuser: what is left of the loop smears.
struct Diffuser {
    buf: [Vec<f32>; 4],
    pos: [usize; 4],
    len: [usize; 4],
}

impl Diffuser {
    fn new(sr: f32, stereo_offset: usize) -> Diffuser {
        let base = [142usize, 107, 379, 277];
        let len = base.map(|d| (((d + stereo_offset) as f32 * sr / 48000.0) as usize).max(4));
        Diffuser {
            buf: len.map(|n| vec![0.0; n]),
            pos: [0; 4],
            len,
        }
    }

    fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
    }

    #[inline]
    fn tick(&mut self, mut x: f32) -> f32 {
        const G: f32 = 0.62;
        for k in 0..4 {
            let d = self.buf[k][self.pos[k]];
            let w = x + G * d;
            let y = d - G * w;
            self.buf[k][self.pos[k]] = w;
            self.pos[k] += 1;
            if self.pos[k] >= self.len[k] {
                self.pos[k] = 0;
            }
            x = y;
        }
        x
    }
}

/// Values that move at the control rate, with the per-sample step.
#[derive(Clone, Copy, Default)]
struct Glide {
    v: f32,
    step: f32,
}

impl Glide {
    fn aim(&mut self, target: f32) {
        self.step = (target - self.v) / CTL as f32;
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.v += self.step;
        self.v
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Cubic (Hermite) read of a loop of `len` frames at `pos` (wraps).
#[inline]
fn read(buf: &[f32], len: usize, pos: f64) -> f32 {
    let lenf = len as f64;
    let mut p = pos % lenf;
    if p < 0.0 {
        p += lenf;
    }
    let i = p as usize;
    let f = (p - i as f64) as f32;
    let at = |k: isize| -> f32 {
        let mut j = i as isize + k;
        if j < 0 {
            j += len as isize;
        } else if j >= len as isize {
            j -= len as isize;
        }
        buf[j as usize]
    };
    let (xm, x0, x1, x2) = (at(-1), at(0), at(1), at(2));
    let c1 = 0.5 * (x1 - xm);
    let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

#[inline]
fn wrap_index(pos: f64, len: usize) -> usize {
    let lenf = len as f64;
    let mut p = pos % lenf;
    if p < 0.0 {
        p += lenf;
    }
    (p as usize).min(len - 1)
}

/// Writing back never goes past full scale: soft above 0.9.
#[inline]
fn soft_ceiling(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 {
        return x;
    }
    let u = (a - 0.9) / 0.1;
    x.signum() * (0.9 + 0.1 * u / (1.0 + u))
}

/// The medium's saturation: a soft curve with some asymmetry (a DC
/// blocker follows), unity gain for small signals, faded in as the drive
/// rises so a fresh medium is transparent.
#[inline]
fn saturate(x: f32, drive: f32, asym: f32) -> f32 {
    if drive <= 1.001 {
        return x;
    }
    let y = drive * x + asym * 0.5 * drive * x * x;
    let s = (y / (1.0 + y.abs())) / drive * (1.0 + 0.35 * (drive - 1.0).min(2.0));
    let w = (drive - 1.0).min(1.0);
    x + w * (s - x)
}

pub struct Engine {
    sr: f32,
    shared: Arc<Shared>,
    pub link: Arc<Link>,
    tape: Option<Box<Tape>>,
    cap: usize,
    pub phase: Phase,
    pub len: usize,
    rec_pos: usize,
    rec_len: usize,
    rec_sq: f64,
    /// Frames left of the seam crossfade after a capture closed.
    seam_left: usize,
    seam: usize,
    splice: usize,
    /// The playhead (frames into the loop).
    ph: usize,
    pub passes: u32,
    /// The loop's fade in and out with the transport, and a dip for jumps.
    run_gain: f32,
    duck: f32,
    jump_to: Option<usize>,
    // Decay.
    progress: f64,
    glide_to: Option<f64>,
    p: f32,
    seed: u32,
    printed: bool,
    // Character glide.
    ch_from: Character,
    ch_to: usize,
    ch_t: f32,
    ch: Character,
    // Transport.
    was_playing: bool,
    beats: f64,
    anchor: Option<f64>,
    // Triggers.
    prev_capture: bool,
    prev_reset: bool,
    prev_rewind: bool,
    restore_pos: Option<usize>,
    // Control rate.
    ctl: usize,
    clock: u64,
    map: [Flake; MAX_FLAKES],
    nmap: usize,
    map_key: (f32, f32, usize, u32, usize),
    flake_g: Glide,
    delay: Glide,
    sag_frac: f32,
    az: f32,
    dry_g: Glide,
    loop_g: Glide,
    out_g: Glide,
    loss_g: Glide,
    side_g: Glide,
    hiss_g: Glide,
    print_g: Glide,
    smear_g: Glide,
    crumble_g: Glide,
    drive: f32,
    asym: f32,
    crackle_rate: f32,
    wow_ph: f64,
    flut_ph: f64,
    drift: f32,
    drift_v: f32,
    // Filters, per channel.
    lp: [Biquad; 2],
    hp: [Biquad; 2],
    pk: [Biquad; 2],
    split: [f32; 2],
    split_a: f32,
    dc: [(f32, f32); 2],
    hiss_lp: [f32; 2],
    hiss_hp: [f32; 2],
    hiss_a: f32,
    print_lp: [f32; 2],
    print_a: f32,
    diff: [Diffuser; 2],
    crackle_env: f32,
    crumble_lp: f32,
    rng: u32,
    limit: f32,
    loop_rms: f32,
    knobs: Knobs,
    /// How much of the medium's tone is in (0 on a fresh loop).
    tone_w: f32,
    // Display.
    orig_peak: [f32; WAVE],
    wave_peak: [f32; WAVE],
    wave_col: usize,
    wave_acc: f32,
    // Saved words this engine last wrote (a loaded state differs).
    data_seen: [u32; data::COUNT],
    publish_in: usize,
    // A copy for the project, in progress.
    snap: Option<Box<Snap>>,
    captures: u32,
    pending_trash: Option<Box<Restore>>,
    /// Put the playhead where the song says, at the next chance.
    resync: bool,
    /// Armed for a capture: Some(true) waits for the bar line.
    armed: Option<bool>,
    /// The old loop fading out under a new recording (frames left).
    fade_old: usize,
    old_len: usize,
}

impl Engine {
    pub fn new(sr: f32, shared: Arc<Shared>, link: Arc<Link>) -> Engine {
        let sr = sr.max(8000.0);
        let tape = Tape::new(sr);
        let cap = (MAX_S * sr.min(96000.0)) as usize;
        let mut e = Engine {
            sr,
            shared,
            link,
            tape: Some(tape),
            cap,
            phase: Phase::Empty,
            len: 0,
            rec_pos: 0,
            rec_len: 0,
            rec_sq: 0.0,
            seam_left: 0,
            seam: ((SEAM_S * sr) as usize).max(8),
            splice: ((SPLICE_S * sr) as usize).max(16),
            ph: 0,
            passes: 0,
            run_gain: 0.0,
            duck: 1.0,
            jump_to: None,
            progress: 0.0,
            glide_to: None,
            p: 0.0,
            seed: 0x5eed,
            printed: false,
            ch_from: CHARACTERS[0],
            ch_to: 0,
            ch_t: 1.0,
            ch: CHARACTERS[0],
            was_playing: false,
            beats: 0.0,
            anchor: None,
            prev_capture: false,
            prev_reset: false,
            prev_rewind: false,
            restore_pos: None,
            ctl: 0,
            clock: 0,
            map: [Flake::default(); MAX_FLAKES],
            nmap: 0,
            map_key: (-1.0, -1.0, usize::MAX, 0, 0),
            flake_g: Glide { v: 1.0, step: 0.0 },
            delay: Glide::default(),
            sag_frac: 0.0,
            az: 0.0,
            dry_g: Glide { v: 1.0, step: 0.0 },
            loop_g: Glide { v: 1.0, step: 0.0 },
            out_g: Glide { v: 1.0, step: 0.0 },
            loss_g: Glide { v: 1.0, step: 0.0 },
            side_g: Glide { v: 1.0, step: 0.0 },
            hiss_g: Glide::default(),
            print_g: Glide::default(),
            smear_g: Glide::default(),
            crumble_g: Glide::default(),
            drive: 1.0,
            asym: 0.0,
            crackle_rate: 0.0,
            wow_ph: 0.0,
            flut_ph: 0.0,
            drift: 0.0,
            drift_v: 0.0,
            lp: [Biquad::default(), Biquad::default()],
            hp: [Biquad::default(), Biquad::default()],
            pk: [Biquad::default(), Biquad::default()],
            split: [0.0; 2],
            split_a: 1.0 - (-std::f32::consts::TAU * 700.0 / sr).exp(),
            dc: [(0.0, 0.0); 2],
            hiss_lp: [0.0; 2],
            hiss_hp: [0.0; 2],
            hiss_a: 0.5,
            print_lp: [0.0; 2],
            print_a: 1.0 - (-std::f32::consts::TAU * 2500.0 / sr).exp(),
            diff: [Diffuser::new(sr, 0), Diffuser::new(sr, 23)],
            crackle_env: 0.0,
            crumble_lp: 0.0,
            rng: 0x2545_f491,
            limit: 1.0,
            loop_rms: 0.0,
            tone_w: 0.0,
            knobs: Knobs::from(&crate::params::PARAMS.map(|p| p.default)),
            orig_peak: [0.0; WAVE],
            wave_peak: [0.0; WAVE],
            wave_col: 0,
            wave_acc: 0.0,
            data_seen: [0; data::COUNT],
            publish_in: 0,
            snap: None,
            captures: 0,
            pending_trash: None,
            resync: false,
            armed: None,
            fade_old: 0,
            old_len: 0,
        };
        e.design_filters();
        e
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        for b in self.lp.iter_mut().chain(&mut self.hp).chain(&mut self.pk) {
            b.reset();
        }
        self.split = [0.0; 2];
        self.dc = [(0.0, 0.0); 2];
        self.hiss_lp = [0.0; 2];
        self.hiss_hp = [0.0; 2];
        self.print_lp = [0.0; 2];
        for d in self.diff.iter_mut() {
            d.reset();
        }
        self.crackle_env = 0.0;
        self.limit = 1.0;
        self.run_gain = 0.0;
        self.was_playing = false;
    }

    /// Whether a loop plays (or waits for the transport).
    pub fn has_loop(&self) -> bool {
        self.phase == Phase::Playing && self.len > 0
    }

    pub fn busy(&self) -> bool {
        self.phase != Phase::Empty
    }

    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn character(&self, values: &[f32]) -> usize {
        (values[CHARACTER] as usize).min(CHARACTERS.len() - 1)
    }

    fn design_filters(&mut self) {
        let c = self.ch;
        let a = self.p.powf(0.85) * self.knobs.fade;
        let a = a.min(1.3);
        let nyq = self.sr * 0.45;
        let high = (19000.0f32 * (c.high / 19000.0).powf(a)).clamp(200.0, nyq);
        let low = (15.0f32 * (c.low / 15.0).powf(a)).clamp(10.0, 2000.0);
        for k in 0..2 {
            self.lp[k].design(Shape::LowPass, self.sr, high, c.high_q, 0.0);
            self.hp[k].design(Shape::HighPass, self.sr, low, 0.6, 0.0);
            self.pk[k].design(
                Shape::Peak,
                self.sr,
                c.peak_hz.min(nyq),
                c.peak_q,
                c.peak_db * a.min(1.0),
            );
        }
        self.hiss_a = 1.0 - (-std::f32::consts::TAU * c.hiss_top.min(nyq) / self.sr).exp();
    }
}

/// Amounts from the parameters (per block).
#[derive(Clone, Copy, Debug)]
struct Knobs {
    flaking: f32,
    wobble: f32,
    hiss: f32,
    fade: f32,
    sag: f32,
    collapse: f32,
    grit: f32,
    print: f32,
    overdub: f32,
}

impl Knobs {
    fn from(values: &[f32]) -> Knobs {
        let k = |i: usize| (values[i] / 100.0).clamp(0.0, 2.0);
        Knobs {
            flaking: k(FLAKING),
            wobble: k(WOBBLE),
            hiss: k(HISS),
            fade: k(FADE),
            sag: k(SAG),
            collapse: k(COLLAPSE),
            grit: k(GRIT),
            print: (values[PRINT] / 100.0).clamp(0.0, 1.0),
            overdub: (values[OVERDUB] / 100.0).clamp(0.0, 1.0),
        }
    }
}

impl Engine {
    /// The loop's length in frames for the current settings.
    fn wanted_len(&self, values: &[f32], tr: &Transport) -> usize {
        let frames = if values[LENGTH_MODE] as usize == LEN_BARS {
            let bars = BAR_COUNTS[(values[BARS] as usize).min(BAR_COUNTS.len() - 1)];
            bars * tr.bar_beats() * 60.0 / tr.bpm() * self.sr as f64
        } else {
            values[SECONDS] as f64 * 0.001 * self.sr as f64
        };
        (frames.round() as usize).clamp((MIN_S * self.sr) as usize, self.cap)
    }

    fn arm(&mut self, values: &[f32], tr: &Transport) {
        self.rec_len = self.wanted_len(values, tr);
        let sync = values[LENGTH_MODE] as usize == LEN_BARS && tr.playing && tr.tempo > 1.0;
        self.armed = Some(sync);
    }

    /// Start recording now (the old loop fades out under it).
    fn begin(&mut self) {
        let sync = self.armed.take().unwrap_or(false);
        self.fade_old = if self.has_loop() {
            (0.01 * self.sr) as usize
        } else {
            0
        };
        self.old_len = self.len;
        self.phase = Phase::Recording;
        self.rec_pos = 0;
        self.rec_sq = 0.0;
        self.orig_peak = [0.0; WAVE];
        self.anchor = sync.then_some(self.beats);
        self.restore_pos = None;
        self.snap_abort();
    }

    /// The recording becomes the loop: its seam is sealed as it plays.
    fn close(&mut self, len: usize) {
        self.len = len.max(8);
        self.phase = Phase::Playing;
        self.ph = 0;
        self.passes = 0;
        self.seam_left = self.seam.min(self.len / 8);
        self.loop_rms = (self.rec_sq / self.len as f64).sqrt() as f32;
        self.captures = self.captures.wrapping_add(1);
        self.seed = niruaudio::music::hash(0x0dec_a7ed, self.captures as u64) & 0xff_ffff;
        self.progress = 0.0;
        self.glide_to = None;
        self.printed = false;
        self.wave_peak = [0.0; WAVE];
        self.fade_old = 0;
        if self.prev_capture {
            self.shared.set_from_audio(CAPTURE, 0.0);
            self.prev_capture = false;
        }
        self.link.loop_gen.fetch_add(1, Ordering::Release);
    }

    fn snap_abort(&mut self) {
        if let Some(mut s) = self.snap.take() {
            s.ok = false;
            self.give_snap(s);
        }
    }

    fn give_snap(&mut self, s: Box<Snap>) {
        if let Ok(mut d) = self.link.snap_done.try_lock() {
            if d.is_none() {
                *d = Some(s);
                return;
            }
        }
        // The keeper has not taken the last one: keep it for later.
        self.snap = Some(s);
    }

    /// Rendering faster than real time: wait (at most 30 s) until the
    /// keeper has handed over the loop the project keeps, so a render
    /// right after opening a project plays it from the first block
    /// instead of starting empty (or capturing anew) for however long the
    /// keeper took (1.6.3).
    fn wait_offline(&self) {
        let (link, sh) = (&self.link, &self.shared);
        if !link.served.load(Ordering::Acquire) || sh.sample_rate.get() < 8000.0 {
            return;
        }
        niruaudio::settle::wait(|| {
            link.settled.is(sh.strings_gen.load(Ordering::Acquire))
                || link.quit.load(Ordering::Acquire)
        });
    }

    /// A loop from the keeper (a loaded project) or a cleared one. The
    /// handed-over box goes back to the keeper with the old buffers in
    /// it, so nothing is freed here.
    fn adopt_restore(&mut self) {
        if self.pending_trash.is_some() {
            if let Ok(mut t) = self.link.trash.try_lock() {
                if t.is_none() {
                    *t = self.pending_trash.take();
                }
            }
        }
        if self.pending_trash.is_some() {
            // Not until the last box went back.
            return;
        }
        let Ok(mut slot) = self.link.restore.try_lock() else {
            return;
        };
        let Some(mut rs) = slot.take() else {
            return;
        };
        drop(slot);
        self.snap_abort();
        self.armed = None;
        self.restore_pos = None;
        if let Some(t) = rs.tape.take() {
            rs.tape = self.tape.replace(t);
        }
        self.len = rs.len.min(self.cap);
        self.phase = if self.len >= 8 {
            Phase::Playing
        } else {
            Phase::Empty
        };
        self.ph = 0;
        self.seam_left = 0;
        self.loop_rms = rs.rms;
        self.orig_peak = rs.peaks;
        self.wave_peak = rs.peaks;
        self.printed = rs.printed;
        self.resync = true;
        self.pending_trash = Some(rs);
        if let Ok(mut t) = self.link.trash.try_lock() {
            if t.is_none() {
                *t = self.pending_trash.take();
            }
        }
    }
}

impl Engine {
    /// The decay the parameters and the progress ask for.
    fn decay_target(&self, values: &[f32]) -> f32 {
        let base = (values[DECAY] / 100.0).clamp(0.0, 1.0);
        if values[EROSION] as usize == ER_MANUAL {
            base
        } else {
            (base + self.progress as f32).clamp(0.0, 1.0)
        }
    }

    /// Seconds of playing to a ghost at this rate (0: it does not move).
    fn seconds_left(&self, values: &[f32]) -> f32 {
        if values[FREEZE] >= 0.5 || self.len == 0 {
            return 0.0;
        }
        let left = 1.0 - self.decay_target(values);
        match values[EROSION] as usize {
            ER_MINUTES => left * MINUTE_COUNTS[(values[MINUTES] as usize).min(10)] * 60.0,
            ER_PASSES => {
                left * PASS_COUNTS[(values[PASSES] as usize).min(14)] * self.len as f32 / self.sr
            }
            _ => 0.0,
        }
    }

    /// Slow values, every `CTL` samples.
    fn control(&mut self, values: &[f32], run: bool) {
        let ctl = CTL as f32;
        let sr = self.sr;
        // The medium glides to a new character over 0.3 s.
        if self.ch_t < 1.0 {
            self.ch_t = (self.ch_t + ctl / (0.3 * sr)).min(1.0);
            self.ch = Character::lerp(
                &self.ch_from,
                &CHARACTERS[self.ch_to],
                smoothstep(self.ch_t),
            );
        }
        // The decay moves while the loop runs.
        let frozen = values[FREEZE] >= 0.5;
        if run && !frozen && self.len > 0 {
            match values[EROSION] as usize {
                ER_MINUTES => {
                    let m = MINUTE_COUNTS[(values[MINUTES] as usize).min(10)] as f64;
                    self.progress += CTL as f64 / (m * 60.0 * sr as f64);
                }
                ER_PASSES => {
                    let n = PASS_COUNTS[(values[PASSES] as usize).min(14)] as f64;
                    self.progress += CTL as f64 / (n * self.len as f64);
                }
                _ => {}
            }
        }
        if let Some(t) = self.glide_to {
            // Back over about two seconds.
            self.progress -= CTL as f64 / (2.0 * sr as f64);
            if self.progress <= t {
                self.progress = t;
                self.glide_to = None;
            }
        }
        self.progress = self.progress.clamp(0.0, 1.0);
        let target = self.decay_target(values);
        let kp = 1.0 - (-ctl / (0.08 * sr)).exp();
        self.p += (target - self.p) * kp;
        if (self.p - target).abs() < 1e-6 {
            self.p = target;
        }
        let p = self.p;
        let c = self.ch;
        let k = self.knobs;
        // The flake map, again when something it depends on moved.
        let len_s = self.len as f32 / sr;
        let key = (
            (p * 2000.0).round(),
            (k.flaking * 100.0).round(),
            self.ch_to + if self.ch_t < 1.0 { 100 } else { 0 },
            self.seed,
            self.len,
        );
        if key != self.map_key {
            self.map_key = key;
            self.nmap = flakes(&c, self.seed, len_s, p, k.flaking, &mut self.map);
        }
        // The read head: wow, flutter and a slow random drift.
        self.wow_ph = (self.wow_ph + ctl as f64 * c.wow_hz as f64 / sr as f64).fract();
        self.flut_ph = (self.flut_ph + ctl as f64 * c.flutter_hz as f64 / sr as f64).fract();
        let w = self.noise();
        self.drift_v += 0.02 * (w - self.drift_v);
        self.drift += (self.drift_v * 1.5 - self.drift) * (ctl / (0.6 * sr));
        let wob = k.wobble;
        let wow = c.wow_ms * wob * p.powf(1.1);
        let flut = c.flutter_ms * wob * p.powf(1.3);
        let drift = c.drift_ms * wob * p;
        let tau = std::f64::consts::TAU;
        let ms = wow * (1.0 + (tau * self.wow_ph).sin() as f32)
            + flut * (1.0 + (tau * self.flut_ph).sin() as f32)
            + drift * (1.0 + self.drift.clamp(-1.0, 1.0));
        self.delay.aim(ms * 0.001 * sr);
        let cents = c.sag_cents * k.sag * p.powf(1.4);
        self.sag_frac = 1.0 - 2f32.powf(-cents / 1200.0);
        self.az = c.azimuth_ms * k.collapse.min(1.5) * p * 0.001 * sr;
        // The flakes under the head.
        if self.len > 0 && self.nmap > 0 {
            let read = self.ph as f32 - self.delay.v - self.sag_frac * self.ph as f32;
            let x = (read / self.len as f32).rem_euclid(1.0);
            let edge = (0.004 * sr / self.len as f32).min(0.05);
            self.flake_g
                .aim(flake_gain(&self.map[..self.nmap], x, edge));
        } else {
            self.flake_g.aim(1.0);
        }
        self.crumble_g
            .aim((0.5 * c.crumble * k.flaking * p * p).min(0.9));
        self.side_g
            .aim(1.0 - (c.collapse * k.collapse * p.powf(1.2)).min(1.0));
        self.loss_g
            .aim(db_to_gain(-c.loss_db * k.fade * p.powf(1.6)));
        self.hiss_g
            .aim(self.loop_rms * db_to_gain(c.hiss_db) * k.hiss * p.powf(1.3));
        self.print_g.aim(if c.print_db > -100.0 {
            db_to_gain(c.print_db) * smoothstep(p) * k.fade.min(1.5)
        } else {
            0.0
        });
        self.smear_g
            .aim(c.smear * smoothstep((p - 0.55) / 0.45) * k.fade.min(1.0));
        self.drive = 1.0 + 3.5 * c.drive * k.grit * p.powf(1.2);
        self.tone_w = smoothstep(p * 25.0);
        self.asym = c.asym;
        self.crackle_rate = c.crackle * k.hiss * p.powf(1.5) / sr;
        let g = |db: f32, off: bool| if off { 0.0 } else { db_to_gain(db) };
        self.dry_g.aim(g(values[DRY], values[DRY] <= -59.99));
        self.loop_g.aim(g(values[LOOP], values[LOOP] <= -59.99));
        self.out_g.aim(db_to_gain(values[OUTPUT]));
        if self.clock % (CTL as u64 * 4) == 0 {
            self.design_filters();
        }
    }

    pub fn process(&mut self, values: &[f32], tr: &Transport, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        if tr.offline {
            self.wait_offline();
        }
        self.adopt_restore();
        self.adopt_data();
        self.knobs = Knobs::from(values);
        // A character change glides from what plays now.
        let want = self.character(values);
        if want != self.ch_to {
            self.ch_from = self.ch;
            self.ch_to = want;
            self.ch_t = 0.0;
        }
        // The transport.
        let playing = tr.playing;
        let bps = tr.bpm() / 60.0 / self.sr as f64;
        if playing {
            let start = !self.was_playing;
            let host = tr.beats;
            let jumped = host.is_some_and(|b| (b - self.beats).abs() > 0.05);
            if start || jumped {
                if let Some(b) = host {
                    self.beats = b;
                }
                self.resync = true;
            }
            if start {
                let auto = values[AUTO] as usize;
                let empty = self.phase == Phase::Empty;
                if ((auto == AUTO_EMPTY && empty) || auto == AUTO_EVERY)
                    && self.phase != Phase::Recording
                {
                    self.arm(values, tr);
                }
            }
        }
        self.was_playing = playing;
        // Triggers (rising edges).
        let cap = values[CAPTURE] >= 0.5;
        if cap && !self.prev_capture && self.phase != Phase::Recording {
            self.arm(values, tr);
        } else if !cap && self.prev_capture {
            // Let go early: cancel the wait, or close the loop here.
            if self.phase == Phase::Recording {
                if self.rec_pos as f32 >= MIN_S * self.sr {
                    let at = self.rec_pos;
                    self.close(at);
                }
            } else {
                self.armed = None;
            }
        }
        self.prev_capture = cap;
        let reset = values[RESET] >= 0.5;
        // Reset and Rewind act on a loop (and spring back); with no loop
        // they wait (the value stays as the host set it).
        let looping = self.len > 0 && self.phase == Phase::Playing;
        if reset && !self.prev_reset && looping {
            self.restore_pos = Some(0);
            self.printed = false;
            self.glide_to = Some(0.0);
            self.shared.set_from_audio(RESET, 0.0);
        }
        self.prev_reset = reset && (self.prev_reset || looping);
        let rewind = values[REWIND] >= 0.5;
        if rewind && !self.prev_rewind && looping {
            self.glide_to = Some((self.progress - 0.2).max(0.0));
            self.shared.set_from_audio(REWIND, 0.0);
        }
        self.prev_rewind = rewind && (self.prev_rewind || looping);
        // Reset copies the original back, a stretch per block.
        if let (Some(pos), Some(t)) = (self.restore_pos, self.tape.as_mut()) {
            let end = (pos + 32768).min(self.len);
            let Tape {
                l: a,
                r: b,
                ol: c,
                or: d,
            } = &mut **t;
            a[pos..end].copy_from_slice(&c[pos..end]);
            b[pos..end].copy_from_slice(&d[pos..end]);
            self.restore_pos = (end < self.len).then_some(end);
            if self.restore_pos.is_none() {
                self.link.loop_gen.fetch_add(1, Ordering::Release);
            }
        }
        self.copy_snap();
        let always = values[PLAY] as usize == PLAY_ALWAYS;
        // Where a loop on the grid should be.
        if self.resync && self.phase == Phase::Playing && self.len > 0 {
            if let (Some(a), true) = (self.anchor, playing && tr.tempo > 1.0) {
                let spb = self.sr as f64 * 60.0 / tr.bpm();
                let at = ((self.beats - a) * spb).rem_euclid(self.len as f64) as usize;
                if self.run_gain < 1e-3 {
                    self.ph = at.min(self.len - 1);
                } else if at.abs_diff(self.ph) > 64 {
                    self.jump_to = Some(at.min(self.len - 1));
                }
            }
            self.resync = false;
        }
        let Some(mut tape) = self.tape.take() else {
            return;
        };
        // The loop fades in and out with the transport over 15 ms.
        let run_step = 1.0 / (0.015 * self.sr);
        let sat_on = self.drive > 1.001;
        for i in 0..n {
            // The loop runs (a capture may close inside the block).
            let run = self.phase == Phase::Playing && (always || playing);
            if self.ctl == 0 {
                self.control(values, run);
            }
            self.ctl += 1;
            if self.ctl >= CTL {
                self.ctl = 0;
            }
            self.clock += 1;
            let (xl, xr) = (l[i], r[i]);
            // Waiting for the bar line?
            if let Some(sync) = self.armed {
                let due = if sync && playing {
                    let bar = tr.bar_beats();
                    let frac = self.beats / bar - (self.beats / bar).floor();
                    frac * bar < bps.max(1e-12)
                } else {
                    true
                };
                if due {
                    self.begin();
                }
            }
            // Recording.
            if self.phase == Phase::Recording {
                let k = self.rec_pos;
                tape.l[k] = xl;
                tape.r[k] = xr;
                tape.ol[k] = xl;
                tape.or[k] = xr;
                self.rec_sq += 0.5 * (xl as f64 * xl as f64 + xr as f64 * xr as f64);
                let col = k * WAVE / self.rec_len.max(1);
                let pk = xl.abs().max(xr.abs());
                if col < WAVE && pk > self.orig_peak[col] {
                    self.orig_peak[col] = pk;
                }
                self.rec_pos += 1;
                if self.rec_pos >= self.rec_len {
                    let len = self.rec_len;
                    self.close(len);
                }
            }
            // The loop.
            let mut wl = 0.0f32;
            let mut wr = 0.0f32;
            self.run_gain = if run {
                (self.run_gain + run_step).min(1.0)
            } else {
                (self.run_gain - run_step).max(0.0)
            };
            if self.fade_old > 0 && self.old_len > 0 {
                // The old loop under a new recording, fading out.
                let g = self.fade_old as f32 / (0.01 * self.sr);
                let at = self.ph.min(self.old_len - 1);
                wl = tape.l[at] * g * self.run_gain;
                wr = tape.r[at] * g * self.run_gain;
                self.ph = (self.ph + 1) % self.old_len;
                self.fade_old -= 1;
            } else if self.phase == Phase::Playing && self.len > 0 && (run || self.run_gain > 0.0) {
                let len = self.len;
                let ph = self.ph;
                // Seal the seam: the first frames after the capture closed
                // cross from what came after the loop into its head.
                if self.seam_left > 0 && ph < self.seam {
                    let t = ph as f32 / self.seam as f32;
                    let w = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                    tape.l[ph] = tape.l[ph] * w + xl * (1.0 - w);
                    tape.r[ph] = tape.r[ph] * w + xr * (1.0 - w);
                    tape.ol[ph] = tape.l[ph];
                    tape.or[ph] = tape.r[ph];
                    self.seam_left -= 1;
                }
                let d = self.delay.next().max(0.0) as f64 + 2.0;
                let sag = self.sag_frac as f64 * ph as f64;
                let ra = ph as f64 - d - sag;
                let az = self.az as f64;
                let mut sl = read(&tape.l, len, ra);
                let mut sr = read(&tape.r, len, ra - az);
                // The splice: the sagging head jumps back under a crossfade.
                if ph + self.splice >= len && len > 4 * self.splice {
                    let t = (ph + self.splice - len) as f32 / self.splice as f32;
                    let b = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                    let rb = ph as f64 - len as f64 - d;
                    sl = sl * (1.0 - b) + read(&tape.l, len, rb) * b;
                    sr = sr * (1.0 - b) + read(&tape.r, len, rb - az) * b;
                }
                // Print-through: the neighbouring layer, dull and faint.
                let pg = self.print_g.next();
                if pg > 1e-6 {
                    let rp = ra + (self.ch.print_s * self.sr) as f64;
                    let at = wrap_index(rp, len);
                    let a = self.print_a;
                    self.print_lp[0] += a * (tape.l[at] - self.print_lp[0]);
                    self.print_lp[1] += a * (tape.r[at] - self.print_lp[1]);
                    sl += pg * self.print_lp[0];
                    sr += pg * self.print_lp[1];
                }
                // Flakes: the highs go first, then everything; the oxide
                // crumbles around them.
                let fg = self.flake_g.next();
                let cd = self.crumble_g.next();
                let mut g = fg;
                if cd > 1e-4 {
                    let w = self.noise();
                    self.crumble_lp += 0.02 * (w - self.crumble_lp);
                    g *= 1.0 - cd * (self.crumble_lp * 6.0).abs().min(1.0);
                }
                if g < 0.9999 {
                    let g_lo = g.powf(0.6);
                    let g_hi = g * g;
                    let a = self.split_a;
                    self.split[0] += a * (sl - self.split[0]);
                    self.split[1] += a * (sr - self.split[1]);
                    sl = self.split[0] * g_lo + (sl - self.split[0]) * g_hi;
                    sr = self.split[1] * g_lo + (sr - self.split[1]) * g_hi;
                } else {
                    let a = self.split_a;
                    self.split[0] += a * (sl - self.split[0]);
                    self.split[1] += a * (sr - self.split[1]);
                }
                // The worn medium.
                if sat_on {
                    sl = saturate(sl, self.drive, self.asym);
                    sr = saturate(sr, self.drive, self.asym);
                }
                // The medium's tone; blended in over the first few percent
                // of wear, so a fresh loop plays exactly as captured.
                let tw = self.tone_w;
                for (c, s) in [&mut sl, &mut sr].into_iter().enumerate() {
                    // DC out (the saturation's bias).
                    let (x1, y1) = self.dc[c];
                    let y = *s - x1 + 0.9995 * y1;
                    self.dc[c] = (*s, y);
                    let f = self.lp[c].tick(self.pk[c].tick(self.hp[c].tick(y)));
                    *s += tw * (f - *s);
                }
                // Stereo falls together.
                let side = self.side_g.next();
                let m = 0.5 * (sl + sr);
                let s = 0.5 * (sl - sr) * side;
                sl = m + s;
                sr = m - s;
                let loss = self.loss_g.next();
                sl *= loss;
                sr *= loss;
                // The ghost: what is left smears.
                let sm = self.smear_g.next();
                if sm > 1e-4 {
                    let dl = self.diff[0].tick(sl);
                    let dr = self.diff[1].tick(sr);
                    sl += sm * (dl - sl);
                    sr += sm * (dr - sr);
                }
                // The noise floor against the loop's own level.
                let hg = self.hiss_g.next();
                if hg > 1e-7 {
                    let a = self.hiss_a;
                    let wl_ = self.noise();
                    let wr_ = self.noise();
                    self.hiss_lp[0] += a * (wl_ - self.hiss_lp[0]);
                    self.hiss_lp[1] += a * (wr_ - self.hiss_lp[1]);
                    self.hiss_hp[0] += 0.02 * (self.hiss_lp[0] - self.hiss_hp[0]);
                    self.hiss_hp[1] += 0.02 * (self.hiss_lp[1] - self.hiss_hp[1]);
                    let nl = self.hiss_lp[0] - self.hiss_hp[0];
                    let nr = self.hiss_lp[1] - self.hiss_hp[1];
                    // Mostly shared: one worn track, not two.
                    let mono = 0.5 + 0.5 * (1.0 - side);
                    sl += hg * (nl * (1.0 - mono * 0.5) + nr * mono * 0.5);
                    sr += hg * (nr * (1.0 - mono * 0.5) + nl * mono * 0.5);
                    if self.crackle_rate > 0.0 {
                        let u = 0.5 + 0.5 * self.noise();
                        if u < self.crackle_rate {
                            self.crackle_env = (0.5 + 0.5 * self.noise().abs()) * 4.0;
                        }
                        if self.crackle_env > 1e-4 {
                            let c = self.crackle_env * self.noise() * hg;
                            sl += c;
                            sr += c * 0.8;
                            self.crackle_env *= 0.82;
                        }
                    }
                }
                // Print and Overdub write back where the head read.
                let frozen = values[FREEZE] >= 0.5;
                let pw = if frozen { 0.0 } else { self.knobs.print * 0.35 };
                let od = self.knobs.overdub;
                if (pw > 0.0 || od > 0.0) && self.restore_pos.is_none() {
                    let at = wrap_index(ra, len);
                    let mut nl = tape.l[at];
                    let mut nr = tape.r[at];
                    if pw > 0.0 {
                        nl += pw * (sl - nl);
                        nr += pw * (sr - nr);
                    }
                    if od > 0.0 {
                        nl = nl * (1.0 - 0.25 * od) + od * xl;
                        nr = nr * (1.0 - 0.25 * od) + od * xr;
                    }
                    // Never past full scale on the loop.
                    tape.l[at] = soft_ceiling(nl);
                    tape.r[at] = soft_ceiling(nr);
                    self.printed |= pw > 0.0 || od > 0.0;
                }
                // What the pass looked like, for the editor.
                let col = ph * WAVE / len;
                if col != self.wave_col {
                    if self.wave_col < WAVE {
                        self.wave_peak[self.wave_col] = self.wave_acc;
                    }
                    self.wave_col = col;
                    self.wave_acc = 0.0;
                }
                self.wave_acc = self.wave_acc.max(sl.abs().max(sr.abs()));
                // On.
                let mut duck = self.duck;
                if let Some(to) = self.jump_to {
                    duck -= 1.0 / 128.0;
                    if duck <= 0.0 {
                        duck = 0.0;
                        self.ph = to;
                        self.jump_to = None;
                    }
                } else if duck < 1.0 {
                    duck = (duck + 1.0 / 128.0).min(1.0);
                }
                self.duck = duck;
                if self.jump_to.is_some() || duck > 0.0 {
                    self.ph += 1;
                    if self.ph >= len {
                        self.ph = 0;
                        self.passes = self.passes.saturating_add(1);
                        if pw > 0.0 || od > 0.0 {
                            self.link.loop_gen.fetch_add(1, Ordering::Release);
                        }
                    }
                }
                let g = self.run_gain * duck;
                wl = sl * g;
                wr = sr * g;
            } else {
                // Nothing plays: keep the glides moving.
                self.delay.next();
                self.print_g.next();
                self.flake_g.next();
                self.crumble_g.next();
                self.side_g.next();
                self.loss_g.next();
                self.smear_g.next();
                self.hiss_g.next();
            }
            if playing {
                self.beats += bps;
            }
            // Out: the input, the loop, the safety limiter.
            let dg = self.dry_g.next();
            let lg = self.loop_g.next();
            let og = self.out_g.next();
            let mut ol = (xl * dg + wl * lg) * og;
            let mut or = (xr * dg + wr * lg) * og;
            let pk = ol.abs().max(or.abs());
            const CEIL: f32 = 0.944; // -0.5 dBFS
            if pk * self.limit > CEIL {
                self.limit = CEIL / pk;
            } else {
                self.limit += (1.0 - self.limit) * 0.00005 * (48000.0 / self.sr);
            }
            ol *= self.limit;
            or *= self.limit;
            l[i] = ol;
            r[i] = or;
        }
        self.tape = Some(tape);
        let run = self.phase == Phase::Playing && (always || playing);
        self.publish(values, run, n);
    }

    /// A copy of the loop for the project, a stretch per block.
    fn copy_snap(&mut self) {
        if self.snap.is_none() {
            if let Ok(mut s) = self.link.snap.try_lock() {
                self.snap = s.take();
            }
            if let Some(s) = self.snap.as_mut() {
                s.pos = 0;
                s.ok = true;
            }
        }
        let Some(mut s) = self.snap.take() else {
            return;
        };
        if self.phase != Phase::Playing || self.len == 0 || s.l.len() < self.len {
            s.ok = false;
            self.give_snap(s);
            return;
        }
        if s.pos == 0 {
            s.len = self.len;
            s.gen = self.link.loop_gen.load(Ordering::Acquire);
        }
        if s.len != self.len {
            s.ok = false;
            self.give_snap(s);
            return;
        }
        let Some(t) = self.tape.as_ref() else {
            self.snap = Some(s);
            return;
        };
        let end = (s.pos + 32768).min(s.len);
        let (src_l, src_r) = if s.original {
            (&t.ol, &t.or)
        } else {
            (&t.l, &t.r)
        };
        let p = s.pos;
        s.l[p..end].copy_from_slice(&src_l[p..end]);
        s.r[p..end].copy_from_slice(&src_r[p..end]);
        s.pos = end;
        if end >= s.len {
            s.printed = self.printed;
            s.rms = self.loop_rms;
            self.give_snap(s);
        } else {
            self.snap = Some(s);
        }
    }

    /// Saved words a loaded state changed: take them over.
    fn adopt_data(&mut self) {
        let sh = &self.shared;
        let get = |i: usize| sh.data_get(i);
        let w = get(data::PROGRESS);
        if w != self.data_seen[data::PROGRESS] {
            self.data_seen[data::PROGRESS] = w;
            self.progress = (f32::from_bits(w) as f64).clamp(0.0, 1.0);
            self.glide_to = None;
        }
        let w = get(data::PASSES);
        if w != self.data_seen[data::PASSES] {
            self.data_seen[data::PASSES] = w;
            self.passes = w;
        }
        let w = get(data::SEED);
        if w != self.data_seen[data::SEED] {
            self.data_seen[data::SEED] = w;
            self.seed = w & 0xff_ffff;
        }
        let (a, s) = (get(data::ANCHOR), get(data::SYNCED));
        if a != self.data_seen[data::ANCHOR] || s != self.data_seen[data::SYNCED] {
            self.data_seen[data::ANCHOR] = a;
            self.data_seen[data::SYNCED] = s;
            self.anchor = (s == 1).then_some(f32::from_bits(a) as f64);
            self.resync = true;
        }
    }

    /// What the editor and the project see.
    fn publish(&mut self, values: &[f32], run: bool, n: usize) {
        if self.publish_in > n {
            self.publish_in -= n;
            return;
        }
        self.publish_in = (0.05 * self.sr) as usize;
        let sh = self.shared.clone();
        let put = |i: usize, v: u32, seen: &mut [u32; data::COUNT]| {
            if seen[i] != v {
                seen[i] = v;
                sh.data_set(i, v);
            }
        };
        put(
            data::PROGRESS,
            (self.progress as f32).to_bits(),
            &mut self.data_seen,
        );
        put(data::PASSES, self.passes, &mut self.data_seen);
        put(data::SEED, self.seed, &mut self.data_seen);
        put(
            data::ANCHOR,
            (self.anchor.unwrap_or(0.0) as f32).to_bits(),
            &mut self.data_seen,
        );
        put(
            data::SYNCED,
            self.anchor.is_some() as u32,
            &mut self.data_seen,
        );
        put(data::LEN, self.len as u32, &mut self.data_seen);
        self.link.phase.store(self.phase as u32, Ordering::Release);
        let sc = &self.shared.scope;
        if sc.len() < scope::END {
            return;
        }
        sc[scope::PHASE].set(if self.armed.is_some() && self.phase != Phase::Recording {
            1.0
        } else {
            self.phase as u32 as f32
        });
        sc[scope::HEAD].set(if self.len > 0 {
            self.ph as f32 / self.len as f32
        } else {
            0.0
        });
        sc[scope::LEN_S].set(if self.phase == Phase::Recording {
            self.rec_len as f32 / self.sr
        } else {
            self.len as f32 / self.sr
        });
        sc[scope::PASS].set(self.passes as f32);
        sc[scope::DECAY].set(self.p);
        sc[scope::PROGRESS].set(self.progress as f32);
        sc[scope::REC].set(if self.phase == Phase::Recording {
            self.rec_pos as f32 / self.rec_len.max(1) as f32
        } else {
            0.0
        });
        sc[scope::SEED].set(self.seed as f32);
        sc[scope::RUN].set(run as u32 as f32);
        sc[scope::LEFT_S].set(self.seconds_left(values));
        sc[scope::PRINTED].set(self.printed as u32 as f32);
        sc[scope::CHAR].set(self.ch_to as f32);
        sc[scope::LEVEL_DB].set(niruaudio::dsp::gain_to_db(self.loss_g.v));
        for k in 0..WAVE {
            sc[scope::ORIG + k].set(self.orig_peak[k]);
            sc[scope::WAVE_NOW + k].set(self.wave_peak[k]);
        }
    }

    /// How long the plugin sounds on its own (a loop: for ever).
    pub fn tail(&self) -> u32 {
        if self.phase == Phase::Empty {
            0
        } else {
            u32::MAX
        }
    }
}

impl Engine {
    /// A slot of what the editor sees (tests).
    pub fn shared_scope(&self, i: usize) -> f32 {
        self.shared.scope.get(i).map(|v| v.get()).unwrap_or(0.0)
    }
    /// The playhead in frames (tests).
    pub fn playhead(&self) -> usize {
        self.ph
    }
    /// The moving part of the decay.
    pub fn progress(&self) -> f32 {
        self.progress as f32
    }
}
