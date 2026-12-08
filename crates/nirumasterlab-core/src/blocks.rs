//! The processing blocks of the mastering chain, in signal order: DC
//! block, tone EQ, dynamic EQ (mud, harshness, sibilance), multiband,
//! glue, warmth (tube, console, transformer), tape, stereo, soft clip.
//! The true-peak limiter is in `limiter`.
//!
//! Every block is allocation free after `new`, smooths what it is given
//! (no zipper noise or clicks when a macro moves) and is stereo. Filters
//! are second-order sections in f64 (direct form I, so redesigning them
//! while a setting glides leaves no steps; see NIRUMASTER's notes).
//! Blocks that are off pass the audio untouched after a short crossfade;
//! the oversampled blocks always run their resampling filters, so their
//! (small) delay never changes and switching them costs nothing in
//! alignment.
use crate::filters::{cascade, coef, db_fast, gain_fast, Coefs, Fade, Section, Smooth};
use crate::os::Os2;
use niruaudio::dsp::Noise;
use std::f64::consts::FRAC_1_SQRT_2;

/// Coefficients are redesigned at most this often while settings glide.
pub const CHUNK: usize = 32;

/// A rational tanh (from NIRUVOC's chain.rs, as NIRUMASTER uses it).
#[inline]
pub fn soft_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Gain reduction in dB for a level with a soft knee (NIRUMASTER).
#[inline]
pub fn reduction(level_db: f32, thresh: f32, ratio: f32, knee: f32) -> f32 {
    let over = level_db - thresh;
    let slope = 1.0 - 1.0 / ratio.max(1.0);
    if over <= -knee * 0.5 {
        0.0
    } else if over >= knee * 0.5 {
        over * slope
    } else {
        let t = over + knee * 0.5;
        slope * t * t / (2.0 * knee)
    }
}

/// A peaking (bell) section, RBJ.
pub fn peaking(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
    if db.abs() < 1e-4 {
        return Coefs::IDENTITY;
    }
    let f = f.min(sr * 0.45);
    let a = 10f64.powf(db as f64 / 40.0);
    let w = 2.0 * std::f64::consts::PI * f as f64 / sr as f64;
    let alpha = w.sin() / (2.0 * q as f64);
    let cw = w.cos();
    let a0 = 1.0 + alpha / a;
    Coefs {
        b0: (1.0 + alpha * a) / a0,
        b1: -2.0 * cw / a0,
        b2: (1.0 - alpha * a) / a0,
        a1: -2.0 * cw / a0,
        a2: (1.0 - alpha / a) / a0,
    }
}

fn shelf_low(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
    if db.abs() < 1e-4 {
        Coefs::IDENTITY
    } else {
        Coefs::low_shelf(sr, f.min(sr * 0.45), q, db)
    }
}

fn shelf_high(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
    if db.abs() < 1e-4 || f >= sr * 0.49 {
        Coefs::IDENTITY
    } else {
        Coefs::high_shelf(sr, f.min(sr * 0.45), q, db)
    }
}

/// A smoothed value per chunk (one-pole, settles in about 40 ms).
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    pub v: f32,
    a: f32,
}

impl Glide {
    pub fn new(v: f32, sr: f32) -> Self {
        Glide {
            v,
            a: 1.0 - (-(CHUNK as f32) / (0.012 * sr)).exp(),
        }
    }
    /// Move toward `t`; true while it still moves.
    #[inline]
    pub fn step(&mut self, t: f32) -> bool {
        let d = t - self.v;
        if d.abs() < 1e-5 * (1.0 + t.abs()) {
            self.v = t;
            false
        } else {
            self.v += self.a * d;
            true
        }
    }
}

// ---------------------------------------------------------------- DC block

/// A 2nd-order Butterworth high-pass at 5 Hz: removes DC and sub-sonic
/// drift without touching the music (-0.1 dB at 20 Hz).
pub struct DcBlock {
    s: [Section; 2],
    on: Fade,
}

impl DcBlock {
    pub fn new(sr: f32) -> Self {
        let c = Coefs::high_pass(sr, 5.0, FRAC_1_SQRT_2);
        DcBlock {
            s: [Section::new(c), Section::new(c)],
            on: Fade::new(1.0, sr, 20.0),
        }
    }
    pub fn reset(&mut self) {
        self.s[0].reset();
        self.s[1].reset();
    }
    #[inline]
    pub fn tick(&mut self, on: bool, l: f64, r: f64) -> (f64, f64) {
        let f = self.on.next(if on { 1.0 } else { 0.0 }) as f64;
        let fl = self.s[0].tick(l);
        let fr = self.s[1].tick(r);
        (l + (fl - l) * f, r + (fr - r) * f)
    }
}

// ---------------------------------------------------------------- tone EQ

/// What the tone EQ does (every gain in dB, frequencies in Hz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneSettings {
    /// Low cut (24 dB/oct); 0 or below 11 Hz: off.
    pub lowcut: f32,
    pub low_freq: f32,
    pub low_db: f32,
    /// A gentle dip above the low shelf that keeps added weight clear.
    pub dip_db: f32,
    pub mid_freq: f32,
    pub mid_db: f32,
    pub mid_q: f32,
    pub high_freq: f32,
    pub high_db: f32,
    pub tilt_db: f32,
    /// A transformer's low bloom (low shelf at 90 Hz).
    pub bloom_db: f32,
    /// Warmth and tape soften the very top (high shelf at 9 kHz).
    pub soft_top_db: f32,
    /// The app's reference match (`refmatch`): gains of a low shelf, seven
    /// bells and a high shelf at `MATCH_FREQS`. All zero (the plugin, and
    /// a project without a match): those sections do not run at all.
    pub match_db: [f32; MATCH_BANDS],
}

/// The bands of the reference match: a low shelf at 60 Hz, bells an
/// octave apart from 125 Hz to 8 kHz, a high shelf at 12 kHz.
pub const MATCH_BANDS: usize = 9;
pub const MATCH_FREQS: [f32; MATCH_BANDS] = [
    60.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 12000.0,
];
/// The bells' Q: about 1.4 octaves wide, so neighbours overlap into a
/// smooth curve.
pub const MATCH_Q: f32 = 1.0;

/// The sections of a match curve.
pub fn match_design(g: &[f32; MATCH_BANDS], sr: f32) -> [Coefs; MATCH_BANDS] {
    let mut c = [Coefs::IDENTITY; MATCH_BANDS];
    for k in 0..MATCH_BANDS {
        c[k] = match k {
            0 => shelf_low(sr, MATCH_FREQS[0], 0.7, g[0]),
            8 => shelf_high(sr, MATCH_FREQS[8], 0.7, g[8]),
            _ => peaking(sr, MATCH_FREQS[k], MATCH_Q, g[k]),
        };
    }
    c
}

impl Default for ToneSettings {
    fn default() -> Self {
        ToneSettings {
            lowcut: 0.0,
            low_freq: 80.0,
            low_db: 0.0,
            dip_db: 0.0,
            mid_freq: 800.0,
            mid_db: 0.0,
            mid_q: 0.8,
            high_freq: 12000.0,
            high_db: 0.0,
            tilt_db: 0.0,
            bloom_db: 0.0,
            soft_top_db: 0.0,
            match_db: [0.0; MATCH_BANDS],
        }
    }
}

/// The tone EQ's own sections, then the match's.
pub const TONE_BASE: usize = 10;
pub const TONE_SECTIONS: usize = TONE_BASE + MATCH_BANDS;

/// The sections of a tone setting (also used to design the linear phase
/// version from the same curve).
pub fn tone_design(t: &ToneSettings, sr: f32) -> [Coefs; TONE_SECTIONS] {
    let mut c = [Coefs::IDENTITY; TONE_SECTIONS];
    // On above 10.5 Hz (10 is Off); 1 to 10 Hz only while it glides to
    // or from Off (see ToneEq::update).
    if t.lowcut > 10.5 || (1.0..10.0).contains(&t.lowcut) {
        let f = t.lowcut.min(sr * 0.2);
        c[0] = Coefs::high_pass(sr, f, 0.541_196_1);
        c[1] = Coefs::high_pass(sr, f, 1.306_563);
    }
    c[2] = shelf_low(sr, t.low_freq, 0.7, t.low_db);
    c[3] = peaking(sr, (t.low_freq * 2.8).min(900.0), 0.9, t.dip_db);
    c[4] = peaking(sr, t.mid_freq, t.mid_q.max(0.2), t.mid_db);
    c[5] = shelf_high(sr, t.high_freq, 0.7, t.high_db);
    c[6] = shelf_low(sr, 1000.0, 0.4, -0.5 * t.tilt_db);
    c[7] = shelf_high(sr, 1000.0, 0.4, 0.5 * t.tilt_db);
    c[8] = shelf_low(sr, 90.0, 0.6, t.bloom_db);
    c[9] = shelf_high(sr, 9000.0, 0.5, t.soft_top_db);
    if t.match_db.iter().any(|g| *g != 0.0) {
        c[TONE_BASE..].copy_from_slice(&match_design(&t.match_db, sr));
    }
    c
}

/// The magnitude of a tone setting in dB at `f`.
pub fn tone_response_db(t: &ToneSettings, sr: f32, f: f32) -> f32 {
    let c = tone_design(t, sr);
    let mut m = 1.0f64;
    for s in c.iter() {
        m *= s.mag2(sr, f);
    }
    (10.0 * m.max(1e-30).log10()) as f32
}

const PACK: usize = 11 + MATCH_BANDS;

pub struct ToneEq {
    sr: f32,
    s: [[Section; TONE_SECTIONS]; 2],
    cur: [Glide; PACK],
    designed: Option<ToneSettings>,
    /// The sections that run: the match's only while it is not flat.
    active: usize,
    /// The low cut leaving: it glides down to about 1.5 Hz, then fades
    /// out over 20 ms instead of stepping to flat (a step left the
    /// filter's slow ringing as a click when Weight swept past zero).
    hp_f: f32,
    hp_target: f32,
    hp_step: f32,
    hp_hz: f32,
}

impl ToneEq {
    pub fn new(sr: f32) -> Self {
        let d = ToneSettings::default();
        let mut e = ToneEq {
            sr,
            s: [[Section::default(); TONE_SECTIONS]; 2],
            cur: [Glide::new(0.0, sr); PACK],
            designed: None,
            active: TONE_BASE,
            hp_f: 0.0,
            hp_target: 0.0,
            hp_step: 1.0 / (0.02 * sr).max(1.0),
            hp_hz: 0.0,
        };
        e.jump(&d);
        e
    }

    fn pack(t: &ToneSettings) -> [f32; PACK] {
        let m = &t.match_db;
        [
            // Off (0 or 10) glides to 1 Hz, so the high-pass leaves (and
            // comes) far below the music instead of stepping at 10.6 Hz.
            if t.lowcut > 10.5 { t.lowcut.ln() } else { 0.0 },
            t.low_freq.ln(),
            t.low_db + 0.0,
            t.mid_freq.ln(),
            t.mid_db,
            t.mid_q.ln(),
            t.high_freq.ln(),
            t.high_db,
            t.tilt_db,
            t.bloom_db + 1e-3 * t.dip_db,
            t.soft_top_db,
            m[0],
            m[1],
            m[2],
            m[3],
            m[4],
            m[5],
            m[6],
            m[7],
            m[8],
        ]
    }

    pub fn reset(&mut self) {
        for ch in self.s.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
    }

    fn design(&mut self, t: ToneSettings) {
        if self.designed == Some(t) {
            return;
        }
        let c = tone_design(&t, self.sr);
        for ch in self.s.iter_mut() {
            for (s, c) in ch.iter_mut().zip(c.iter()) {
                s.c = *c;
            }
        }
        let on = t.match_db.iter().any(|g| *g != 0.0);
        if on && self.active == TONE_BASE {
            // The match comes in from flat: its sections start clean.
            for ch in self.s.iter_mut() {
                for s in ch[TONE_BASE..].iter_mut() {
                    s.reset();
                }
            }
        }
        self.active = if on { TONE_SECTIONS } else { TONE_BASE };
        self.designed = Some(t);
    }

    pub fn jump(&mut self, t: &ToneSettings) {
        let p = Self::pack(t);
        for (g, v) in self.cur.iter_mut().zip(p) {
            g.v = v;
        }
        let on = t.lowcut > 10.5;
        self.hp_f = if on { 1.0 } else { 0.0 };
        self.hp_target = self.hp_f;
        self.hp_hz = if on { t.lowcut } else { 0.0 };
        self.design(*t);
    }

    /// The low cut in `g`, held at its last frequency while it fades out.
    fn hold_lowcut(&mut self, mut g: ToneSettings) -> ToneSettings {
        let on = g.lowcut > 10.5 || (1.0..10.0).contains(&g.lowcut);
        if on {
            if self.hp_f <= 0.0 {
                // Coming in from flat: the sections ran as identity, so
                // their history is the input; full at once, as before.
                self.hp_f = 1.0;
            }
            self.hp_target = 1.0;
            self.hp_hz = g.lowcut;
        } else {
            self.hp_target = 0.0;
            if self.hp_f > 0.0 && self.hp_hz >= 1.0 {
                g.lowcut = self.hp_hz.min(9.9);
            }
        }
        g
    }

    /// Glide toward `t`; call once per chunk.
    pub fn update(&mut self, t: &ToneSettings) {
        let p = Self::pack(t);
        let mut moving = false;
        for (g, v) in self.cur.iter_mut().zip(p) {
            moving |= g.step(v);
        }
        if !moving {
            let g = self.hold_lowcut(*t);
            self.design(g);
            return;
        }
        let c = &self.cur;
        // The dip follows Weight (it is packed with the bloom only to
        // notice changes); interpolate it with the low gain.
        let lowcut = c[0].v.exp();
        let g = ToneSettings {
            lowcut: if t.lowcut > 10.5 || lowcut > 1.5 {
                // 10 to 10.5 Hz reads as Off in tone_design: step over it
                // so the filter never drops out in the middle of a glide.
                let f = lowcut.max(1.0);
                if (10.0..=10.5).contains(&f) {
                    10.51
                } else {
                    f
                }
            } else {
                0.0
            },
            low_freq: c[1].v.exp(),
            low_db: c[2].v,
            dip_db: t.dip_db,
            mid_freq: c[3].v.exp(),
            mid_db: c[4].v,
            mid_q: c[5].v.exp(),
            high_freq: c[6].v.exp(),
            high_db: c[7].v,
            tilt_db: c[8].v,
            bloom_db: t.bloom_db,
            soft_top_db: c[10].v,
            match_db: std::array::from_fn(|k| c[11 + k].v),
        };
        let g = self.hold_lowcut(g);
        self.design(g);
    }

    #[inline]
    pub fn tick(&mut self, l: f64, r: f64) -> (f64, f64) {
        if self.hp_f != self.hp_target {
            return self.tick_fading(l, r);
        }
        if self.active == TONE_BASE {
            (
                cascade(&mut self.s[0][..TONE_BASE], l),
                cascade(&mut self.s[1][..TONE_BASE], r),
            )
        } else {
            (cascade(&mut self.s[0], l), cascade(&mut self.s[1], r))
        }
    }

    /// One sample while the low cut fades out: its two sections mixed
    /// with their input.
    #[cold]
    fn tick_fading(&mut self, l: f64, r: f64) -> (f64, f64) {
        let d = (self.hp_target - self.hp_f).clamp(-self.hp_step, self.hp_step);
        self.hp_f = if (self.hp_target - self.hp_f).abs() <= self.hp_step {
            self.hp_target
        } else {
            self.hp_f + d
        };
        let f = self.hp_f as f64;
        let end = self.active;
        let mut out = [l, r];
        for (ch, x) in out.iter_mut().enumerate() {
            let y = cascade(&mut self.s[ch][..2], *x);
            *x = cascade(&mut self.s[ch][2..end], *x + (y - *x) * f);
        }
        if self.hp_f <= 0.0 {
            // Faded out: flat from here on (identity sections pass the
            // input exactly and keep it as their history).
            self.hp_hz = 0.0;
            for ch in self.s.iter_mut() {
                ch[0].c = Coefs::IDENTITY;
                ch[1].c = Coefs::IDENTITY;
            }
            self.designed = None;
        }
        (out[0], out[1])
    }
}

// ---------------------------------------------------------------- dynamic EQ

/// Clarity and the de-esser: bands that dip only when they stick out of
/// the music's own balance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DynSettings {
    pub mud_freq: f32,
    /// Largest dynamic cut (dB).
    pub mud_depth: f32,
    /// A part of the depth that is always there (gentle static de-mud).
    pub mud_static: f32,
    pub res_freq: f32,
    pub res_depth: f32,
    pub deess_freq: f32,
    pub deess_depth: f32,
    /// Where the de-esser listens and cuts (0.15): 0 both channels,
    /// 1 the mid, 2 the side.
    pub deess_mode: usize,
}

struct DynBand {
    det: Section,
    fast: f32,
    slow: f32,
    gr: f32,
    filt: [Section; 2],
    q: f32,
    /// Detector and cut frequency.
    freq: f32,
}

impl DynBand {
    fn new(sr: f32, f: f32, q: f32) -> Self {
        let mut b = DynBand {
            det: Section::default(),
            fast: 1e-9,
            slow: 1e-9,
            gr: 0.0,
            filt: [Section::default(); 2],
            q,
            freq: 0.0,
        };
        b.retune(sr, f);
        b
    }

    fn retune(&mut self, sr: f32, f: f32) {
        if (f - self.freq).abs() > 0.5 {
            self.freq = f;
            let f = f.min(sr * 0.42);
            // A band-pass for the detector (constant peak gain).
            let w = 2.0 * std::f64::consts::PI * f as f64 / sr as f64;
            let alpha = w.sin() / (2.0 * self.q as f64);
            let a0 = 1.0 + alpha;
            self.det.c = Coefs {
                b0: alpha / a0,
                b1: 0.0,
                b2: -alpha / a0,
                a1: -2.0 * w.cos() / a0,
                a2: (1.0 - alpha) / a0,
            };
        }
    }

    fn reset(&mut self) {
        self.det.reset();
        self.filt[0].reset();
        self.filt[1].reset();
        self.fast = 1e-9;
        self.slow = 1e-9;
        self.gr = 0.0;
    }
}

pub struct DynEq {
    sr: f32,
    bands: [DynBand; 3],
    full_fast: f32,
    full_slow: f32,
    fast_a: f32,
    fast_r: f32,
    slow_a: f32,
    gr_a: f32,
    pub peak_gr: [f32; 3],
    count: usize,
}

impl DynEq {
    pub fn new(sr: f32) -> Self {
        DynEq {
            sr,
            bands: [
                DynBand::new(sr, 300.0, 1.2),
                DynBand::new(sr, 3500.0, 2.0),
                DynBand::new(sr, 7000.0, 1.4),
            ],
            full_fast: 1e-9,
            full_slow: 1e-9,
            fast_a: coef(sr, 4.0),
            fast_r: coef(sr, 60.0),
            slow_a: coef(sr, 1500.0),
            gr_a: coef(sr / CHUNK as f32, 15.0),
            peak_gr: [0.0; 3],
            count: 0,
        }
    }

    pub fn reset(&mut self) {
        for b in self.bands.iter_mut() {
            b.reset();
        }
        self.full_fast = 1e-9;
        self.full_slow = 1e-9;
        self.count = 0;
    }

    /// Process a chunk in place (the cut filters are redesigned once per chunk).
    pub fn process(&mut self, s: &DynSettings, l: &mut [f64], r: &mut [f64]) {
        let sr = self.sr;
        let depth = [s.mud_depth, s.res_depth, s.deess_depth];
        if depth.iter().all(|d| *d <= 0.01) && self.bands.iter().all(|b| b.gr < 0.01) {
            for b in self.bands.iter_mut() {
                b.gr = 0.0;
                b.filt[0].c = Coefs::IDENTITY;
                b.filt[1].c = Coefs::IDENTITY;
            }
            self.peak_gr = [0.0; 3];
            return;
        }
        self.bands[0].retune(sr, s.mud_freq);
        self.bands[1].retune(sr, s.res_freq);
        self.bands[2].retune(sr, s.deess_freq);
        // Detect over the chunk.
        let mut bmax = [0.0f32; 3];
        let side_ess = s.deess_mode == 2;
        for i in 0..l.len() {
            let m = 0.5 * (l[i] + r[i]);
            let sd = if side_ess { 0.5 * (l[i] - r[i]) } else { m };
            let p = (m * m) as f32;
            let a = if p > self.full_fast {
                self.fast_a
            } else {
                self.fast_r
            };
            self.full_fast += a * (p - self.full_fast);
            self.full_slow += self.slow_a * (p - self.full_slow);
            for (k, b) in self.bands.iter_mut().enumerate() {
                let y = b.det.tick(if k == 2 { sd } else { m });
                let q = (y * y) as f32;
                let a = if q > b.fast { self.fast_a } else { self.fast_r };
                b.fast += a * (q - b.fast);
                b.slow += self.slow_a * (q - b.slow);
                bmax[k] = bmax[k].max(b.fast);
            }
        }
        let full_f = db_fast(self.full_fast.max(1e-12)) * 0.5;
        let full_s = db_fast(self.full_slow.max(1e-12)) * 0.5;
        // Thresholds: how far a band must rise against its own balance.
        const THRESH: [f32; 3] = [1.5, 2.0, 2.5];
        const RANGE: [f32; 3] = [6.0, 6.0, 8.0];
        for (k, b) in self.bands.iter_mut().enumerate() {
            let band_f = db_fast(bmax[k].max(1e-12)) * 0.5;
            let band_s = db_fast(b.slow.max(1e-12)) * 0.5;
            // Quiet passages are left alone (below about -60 dBFS).
            let gate = ((full_s + 60.0) / 10.0).clamp(0.0, 1.0);
            let excess = (band_f - full_f) - (band_s - full_s) - THRESH[k];
            let dynamic = (excess / RANGE[k]).clamp(0.0, 1.0);
            let stat = if k == 0 { s.mud_static } else { 0.0 };
            let want = (depth[k] * (stat + (1.0 - stat) * dynamic) * gate).max(0.0);
            b.gr += self.gr_a * (want - b.gr);
            if b.gr < 0.005 {
                b.filt[0].c = Coefs::IDENTITY;
                b.filt[1].c = Coefs::IDENTITY;
            } else {
                let c = if k == 2 {
                    shelf_high(sr, b.freq * 0.85, 0.7, -b.gr)
                } else {
                    peaking(sr, b.freq, b.q * 0.8, -b.gr)
                };
                b.filt[0].c = c;
                b.filt[1].c = c;
            }
            self.peak_gr[k] = self.peak_gr[k].max(b.gr);
        }
        if s.deess_mode == 0 {
            for i in 0..l.len() {
                let (mut x, mut y) = (l[i], r[i]);
                for b in self.bands.iter_mut() {
                    x = b.filt[0].tick(x);
                    y = b.filt[1].tick(y);
                }
                l[i] = x;
                r[i] = y;
            }
        } else {
            // The de-esser on the mid or the side only.
            let side = s.deess_mode == 2;
            for i in 0..l.len() {
                let (mut x, mut y) = (l[i], r[i]);
                for b in self.bands[..2].iter_mut() {
                    x = b.filt[0].tick(x);
                    y = b.filt[1].tick(y);
                }
                let (mut m, mut sd) = (0.5 * (x + y), 0.5 * (x - y));
                if side {
                    sd = self.bands[2].filt[0].tick(sd);
                } else {
                    m = self.bands[2].filt[0].tick(m);
                }
                l[i] = m + sd;
                r[i] = m - sd;
            }
        }
        self.count += 1;
    }
}

// ---------------------------------------------------------------- multiband

/// The three-way split of one channel (Linkwitz-Riley 4th order, the low
/// band through the high crossover's all-pass), from NIRUMASTER.
#[derive(Clone, Copy, Default)]
struct Split {
    lp1: [Section; 2],
    hp1: [Section; 2],
    lp2: [Section; 2],
    hp2: [Section; 2],
    ap2: Section,
}

impl Split {
    fn design(&mut self, sr: f32, f1: f32, f2: f32) {
        let q = FRAC_1_SQRT_2;
        let (l1, h1) = (Coefs::low_pass(sr, f1, q), Coefs::high_pass(sr, f1, q));
        let (l2, h2) = (Coefs::low_pass(sr, f2, q), Coefs::high_pass(sr, f2, q));
        for k in 0..2 {
            self.lp1[k].c = l1;
            self.hp1[k].c = h1;
            self.lp2[k].c = l2;
            self.hp2[k].c = h2;
        }
        self.ap2.c = Coefs::all_pass(sr, f2, q);
    }

    #[inline]
    fn tick(&mut self, x: f64) -> [f64; 3] {
        let low = cascade(&mut self.lp1, x);
        let rest = cascade(&mut self.hp1, x);
        let mid = cascade(&mut self.lp2, rest);
        let high = cascade(&mut self.hp2, rest);
        [self.ap2.tick(low), mid, high]
    }

    fn reset(&mut self) {
        for s in self
            .lp1
            .iter_mut()
            .chain(self.hp1.iter_mut())
            .chain(self.lp2.iter_mut())
            .chain(self.hp2.iter_mut())
        {
            s.reset();
        }
        self.ap2.reset();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MbSettings {
    /// 0..1 per band: how firmly each band is held steady.
    pub amount: [f32; 3],
    pub xlow: f32,
    pub xhigh: f32,
    /// Per band settings (0.15); None follows the amount ("Auto").
    /// Threshold: dB the band's peaks rise over its own level.
    pub thr: [Option<f32>; 3],
    pub ratio: [Option<f32>; 3],
    pub attack_ms: [Option<f32>; 3],
    pub release_ms: [Option<f32>; 3],
    /// The band's level after it (dB).
    pub gain_db: [f32; 3],
}

impl MbSettings {
    /// A band set by hand (it holds even with the amount at zero).
    pub fn explicit(&self, k: usize) -> bool {
        self.thr[k].is_some() || self.ratio[k].is_some()
    }
}

/// Holds each band steady against its own recent level: peaks that rise
/// above the band's three second average are pulled back (level
/// independent, so presets behave the same on quiet and loud mixes).
pub struct Multiband {
    sr: f32,
    split: [Split; 2],
    fast: [f32; 3],
    slow: [f32; 3],
    gr: [f32; 3],
    att: [f32; 3],
    rel: [f32; 3],
    slow_a: f32,
    on: Fade,
    f1: Glide,
    f2: Glide,
    designed: (f32, f32),
    pub peak_gr: [f32; 3],
    g: [f32; 3],
    g_target: [f32; 3],
    tick: u32,
    /// Band solo gains (listening only; 1 when nothing is soloed).
    solo_g: [f32; 3],
    solo_step: f32,
    /// The attack and release times the coefficients are for (ms).
    att_ms: [f32; 3],
    rel_ms: [f32; 3],
    /// Band gains (linear, glide per sample).
    band_g: [f32; 3],
    band_a: f32,
}

const MB_TIME: [(f32, f32); 3] = [(25.0, 250.0), (12.0, 160.0), (5.0, 90.0)];

impl Multiband {
    pub fn new(sr: f32) -> Self {
        let mut m = Multiband {
            sr,
            split: [Split::default(); 2],
            fast: [1e-9; 3],
            slow: [1e-9; 3],
            gr: [0.0; 3],
            att: [0.0; 3],
            rel: [0.0; 3],
            slow_a: coef(sr, 3000.0),
            on: Fade::new(0.0, sr, 30.0),
            f1: Glide::new(150f32.ln(), sr),
            f2: Glide::new(4000f32.ln(), sr),
            designed: (0.0, 0.0),
            peak_gr: [0.0; 3],
            g: [1.0; 3],
            g_target: [1.0; 3],
            tick: 0,
            solo_g: [1.0; 3],
            solo_step: 1.0 / (0.015 * sr).max(1.0),
            att_ms: [MB_TIME[0].0, MB_TIME[1].0, MB_TIME[2].0],
            rel_ms: [MB_TIME[0].1, MB_TIME[1].1, MB_TIME[2].1],
            band_g: [1.0; 3],
            band_a: coef(sr, 20.0),
        };
        for (k, (a, r)) in MB_TIME.iter().enumerate() {
            m.att[k] = coef(sr, *a);
            m.rel[k] = coef(sr, *r);
        }
        m.redesign(150.0, 4000.0);
        m
    }

    fn redesign(&mut self, f1: f32, f2: f32) {
        let f2 = f2.max(f1 * 2.0).min(self.sr * 0.4);
        if (f1, f2) != self.designed {
            for s in self.split.iter_mut() {
                s.design(self.sr, f1, f2);
            }
            self.designed = (f1, f2);
        }
    }

    pub fn reset(&mut self) {
        self.split[0].reset();
        self.split[1].reset();
        self.fast = [1e-9; 3];
        self.slow = [1e-9; 3];
        self.gr = [0.0; 3];
    }

    pub fn jump(&mut self, s: &MbSettings) {
        self.f1.v = s.xlow.ln();
        self.f2.v = s.xhigh.ln();
        self.redesign(s.xlow, s.xhigh);
        let on = s.amount.iter().any(|a| *a > 0.001)
            || (0..3).any(|k| s.explicit(k) || s.gain_db[k] != 0.0);
        self.on.set(if on { 1.0 } else { 0.0 });
        for k in 0..3 {
            if s.gain_db[k] != 0.0 {
                self.band_g[k] = niruaudio::dsp::db_to_gain(s.gain_db[k]);
            }
        }
    }

    /// `solo`: hear only that band (listening only, never in a render).
    pub fn process(&mut self, s: &MbSettings, solo: Option<usize>, l: &mut [f64], r: &mut [f64]) {
        let active: [bool; 3] = std::array::from_fn(|k| s.amount[k] > 0.001 || s.explicit(k));
        let compress = active.iter().any(|a| *a);
        let soloing = solo.is_some() || self.solo_g.iter().any(|g| *g != 1.0);
        let gains = s.gain_db.iter().any(|g| *g != 0.0) || self.band_g.iter().any(|g| *g != 1.0);
        let on = compress || soloing || gains;
        if !on && self.on.v <= 0.0 {
            self.peak_gr = [0.0; 3];
            return;
        }
        if self.f1.step(s.xlow.ln()) | self.f2.step(s.xhigh.ln()) {
            self.redesign(self.f1.v.exp(), self.f2.v.exp());
        } else {
            self.redesign(s.xlow, s.xhigh);
        }
        let ratio = s.amount.map(|a| 1.0 + 3.0 * a);
        let thresh = s.amount.map(|a| 4.5 - 2.5 * a);
        let max_gr = s.amount.map(|a| 2.0 + 6.0 * a);
        // Per band settings by hand (0.15): their own threshold and
        // ratio, room for deep holds, their own times.
        let ratio: [f32; 3] = std::array::from_fn(|k| s.ratio[k].unwrap_or(ratio[k]));
        let thresh: [f32; 3] = std::array::from_fn(|k| s.thr[k].unwrap_or(thresh[k]));
        let max_gr: [f32; 3] =
            std::array::from_fn(|k| if s.explicit(k) { 24.0 } else { max_gr[k] });
        for k in 0..3 {
            let a = s.attack_ms[k].unwrap_or(MB_TIME[k].0);
            if a != self.att_ms[k] {
                self.att_ms[k] = a;
                self.att[k] = coef(self.sr, a);
            }
            let r = s.release_ms[k].unwrap_or(MB_TIME[k].1);
            if r != self.rel_ms[k] {
                self.rel_ms[k] = r;
                self.rel[k] = coef(self.sr, r);
            }
        }
        let band_t = s.gain_db.map(|g| {
            if g == 0.0 {
                1.0
            } else {
                niruaudio::dsp::db_to_gain(g)
            }
        });
        for i in 0..l.len() {
            let f = self.on.next(if on { 1.0 } else { 0.0 });
            let bl = self.split[0].tick(l[i]);
            let br = self.split[1].tick(r[i]);
            let mut ol = 0.0;
            let mut or = 0.0;
            for k in 0..3 {
                let p = (bl[k] * bl[k]).max(br[k] * br[k]) as f32;
                let a = if p > self.fast[k] {
                    self.att[k]
                } else {
                    self.rel[k]
                };
                self.fast[k] += a * (p - self.fast[k]);
                // The slow reference follows the detector (same bias), and
                // catches up quickly when it is far below (a start).
                let sa = if self.fast[k] > self.slow[k] * 8.0 {
                    self.slow_a * 10.0
                } else {
                    self.slow_a
                };
                self.slow[k] += sa * (self.fast[k] - self.slow[k]);
                // The gain is worked out every eighth sample (the
                // detector is far slower than that) and glides between.
                if self.tick % 8 == 0 {
                    let over =
                        (db_fast(self.fast[k].max(1e-12)) - db_fast(self.slow[k].max(1e-12))) * 0.5;
                    let want = if active[k] {
                        reduction(over, thresh[k], ratio[k], 6.0).min(max_gr[k])
                    } else {
                        0.0
                    };
                    // The detector already has the attack; smooth only a little.
                    self.gr[k] += 0.15 * (want - self.gr[k]);
                    self.peak_gr[k] = self.peak_gr[k].max(self.gr[k]);
                    self.g_target[k] = gain_fast(-self.gr[k]);
                }
                self.g[k] += (self.g_target[k] - self.g[k]) * 0.125;
                let mut g = self.g[k];
                if gains {
                    let d = band_t[k] - self.band_g[k];
                    self.band_g[k] = if d.abs() < 1e-6 {
                        band_t[k]
                    } else {
                        self.band_g[k] + self.band_a * d
                    };
                    g *= self.band_g[k];
                }
                if soloing {
                    let t = if solo.is_none_or(|b| b == k) {
                        1.0
                    } else {
                        0.0
                    };
                    let d = (t - self.solo_g[k]).clamp(-self.solo_step, self.solo_step);
                    self.solo_g[k] += d;
                    g *= self.solo_g[k];
                }
                let g = g as f64;
                ol += bl[k] * g;
                or += br[k] * g;
            }
            self.tick = self.tick.wrapping_add(1);
            let f = f as f64;
            l[i] += (ol - l[i]) * f;
            r[i] += (or - r[i]) * f;
        }
    }
}

// ---------------------------------------------------------------- glue

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlueSettings {
    pub amount: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    /// 0 for program dependent.
    pub release_ms: f32,
    pub mix: f32,
}

/// A stereo-linked bus compressor with a side-chain high-pass (the lows
/// do not pump it), a soft knee and program dependent release. Its
/// threshold sits relative to the nominal level the chain is voiced for.
pub struct Glue {
    sr: f32,
    sc: [Section; 2],
    env: f32,
    env_a: f32,
    gr: f32,
    att: f32,
    avg_gr: f32,
    avg_a: f32,
    on: Fade,
    mix: Smooth,
    attack_ms: f32,
    pub peak_gr: f32,
}

impl Glue {
    pub fn new(sr: f32) -> Self {
        let c = Coefs::high_pass(sr, 90.0, FRAC_1_SQRT_2);
        Glue {
            sr,
            sc: [Section::new(c), Section::new(c)],
            env: 1e-9,
            env_a: coef(sr, 5.0),
            gr: 0.0,
            att: coef(sr, 10.0),
            avg_gr: 0.0,
            avg_a: coef(sr, 1500.0),
            on: Fade::new(0.0, sr, 30.0),
            mix: Smooth::new(1.0, coef(sr, 20.0)),
            attack_ms: 10.0,
            peak_gr: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.sc[0].reset();
        self.sc[1].reset();
        self.env = 1e-9;
        self.gr = 0.0;
        self.avg_gr = 0.0;
    }

    pub fn jump(&mut self, s: &GlueSettings) {
        self.on.set(if s.amount > 0.001 { 1.0 } else { 0.0 });
        self.mix.v = s.mix;
    }

    /// The threshold for an amount (dBFS of the detector, about -18 LUFS
    /// program reads -16 to -12 there on its loud parts).
    pub fn threshold(amount: f32) -> f32 {
        -6.0 - 14.0 * amount
    }

    pub fn process(&mut self, s: &GlueSettings, l: &mut [f64], r: &mut [f64]) {
        let on = s.amount > 0.001;
        if !on && self.on.v <= 0.0 {
            self.peak_gr = 0.0;
            self.gr = 0.0;
            return;
        }
        if (s.attack_ms - self.attack_ms).abs() > 1e-3 {
            self.attack_ms = s.attack_ms;
            self.att = coef(self.sr, s.attack_ms.max(0.1));
        }
        let thresh = Self::threshold(s.amount);
        let ratio = s.ratio.max(1.0);
        for i in 0..l.len() {
            let f = self.on.next(if on { 1.0 } else { 0.0 });
            let mix = self.mix.next(s.mix) as f64;
            let a = self.sc[0].tick(l[i]);
            let b = self.sc[1].tick(r[i]);
            let p = (a * a).max(b * b) as f32;
            self.env += self.env_a * (p - self.env);
            let level = db_fast(self.env.max(1e-12)) * 0.5 + 3.0;
            let want = reduction(level, thresh, ratio, 6.0);
            if want > self.gr {
                self.gr += self.att * (want - self.gr);
            } else {
                let ms = if s.release_ms <= 0.0 {
                    // Program dependent: short peaks recover in about
                    // 100 ms, sustained reduction over about 1.2 s.
                    let sustained = (self.avg_gr / self.gr.max(0.1)).clamp(0.0, 1.0);
                    100.0 + 1100.0 * sustained
                } else {
                    s.release_ms
                };
                // A per sample release coefficient without exp():
                // 1 - exp(-1/(ms*sr/1000)) ~ 1000/(ms*sr).
                let rel = (1000.0 / (ms * self.sr)).min(1.0);
                self.gr += rel * (want - self.gr);
            }
            self.avg_gr += self.avg_a * (self.gr - self.avg_gr);
            self.peak_gr = self.peak_gr.max(self.gr);
            let g = gain_fast(-self.gr) as f64;
            let wet = 1.0 - (1.0 - g) * mix;
            let g = 1.0 + (wet - 1.0) * f as f64;
            l[i] *= g;
            r[i] *= g;
        }
    }
}

// ---------------------------------------------------------------- punch

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PunchSettings {
    /// 0..1; 0 is off (the stage does not touch the audio).
    pub amount: f32,
    /// 0 fast, 1 medium, 2 slow.
    pub speed: usize,
}

/// Punch (0.15): an upward transient shaper. A fast and a slow envelope
/// of the peaks; where the fast one rises over the slow one (the attack
/// of a hit) the gain goes up, by up to 6 dB at 100 %, and comes back as
/// the slow envelope catches up. Nothing is turned down, so it restores
/// what the multiband and the glue took off the attacks.
pub struct Punch {
    sr: f32,
    fast: f32,
    slow: f32,
    g: f32,
    att_f: f32,
    rel_f: f32,
    att_s: f32,
    rel_s: f32,
    g_a: f32,
    speed: usize,
    mix: Fade,
}

/// Per speed: the fast envelope's release and the slow one's attack (ms).
const PUNCH_TIMES: [(f32, f32); 3] = [(10.0, 12.0), (20.0, 30.0), (40.0, 60.0)];

impl Punch {
    pub fn new(sr: f32) -> Self {
        let mut p = Punch {
            sr,
            fast: 0.0,
            slow: 0.0,
            g: 0.0,
            att_f: coef(sr, 0.3),
            rel_f: 0.0,
            att_s: 0.0,
            rel_s: coef(sr, 250.0),
            g_a: coef(sr, 0.8),
            speed: usize::MAX,
            mix: Fade::new(0.0, sr, 30.0),
        };
        p.times(1);
        p
    }

    fn times(&mut self, speed: usize) {
        if speed != self.speed {
            let (rf, a) = PUNCH_TIMES[speed.min(2)];
            self.rel_f = coef(self.sr, rf);
            self.att_s = coef(self.sr, a);
            self.speed = speed;
        }
    }

    pub fn reset(&mut self) {
        self.fast = 0.0;
        self.slow = 0.0;
        self.g = 0.0;
    }

    pub fn jump(&mut self, s: &PunchSettings) {
        self.mix.set(if s.amount > 0.001 { 1.0 } else { 0.0 });
    }

    pub fn process(&mut self, s: &PunchSettings, l: &mut [f64], r: &mut [f64]) {
        let on = s.amount > 0.001;
        if !on && self.mix.v <= 0.0 {
            return;
        }
        self.times(s.speed);
        let depth = 6.0 * s.amount.clamp(0.0, 1.0);
        for i in 0..l.len() {
            let f = self.mix.next(if on { 1.0 } else { 0.0 });
            let p = l[i].abs().max(r[i].abs()) as f32;
            let a = if p > self.fast {
                self.att_f
            } else {
                self.rel_f
            };
            self.fast += a * (p - self.fast);
            let a = if p > self.slow {
                self.att_s
            } else {
                self.rel_s
            };
            self.slow += a * (p - self.slow);
            let rise = db_fast(self.fast.max(1e-9)) - db_fast(self.slow.max(1e-9));
            // Quiet passages are left alone (below about -50 dBFS).
            let gate = ((db_fast(self.slow.max(1e-9)) + 50.0) / 10.0).clamp(0.0, 1.0);
            let want = depth * (rise / 6.0).clamp(0.0, 1.0) * gate;
            self.g += self.g_a * (want - self.g);
            let gain = 1.0 + (gain_fast(self.g) - 1.0) * f;
            l[i] *= gain as f64;
            r[i] *= gain as f64;
        }
    }
}

// ---------------------------------------------------------------- warmth

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WarmthSettings {
    /// 0..1.
    pub amount: f32,
    /// 0 tube, 1 console, 2 transformer.
    pub kind: usize,
}

/// Harmonic colour at twice the sample rate: Tube (an offset curve, even
/// and odd harmonics), Console (a symmetric, gentle curve: odd harmonics,
/// a little density) or Transformer (the lows saturate first). Drive goes
/// into the curve and the same comes back out, so quiet material keeps
/// its level and only the loud parts thicken.
pub struct Warmth {
    os: [Os2; 2],
    /// Transformer: lows lifted into the curve and taken down after.
    pre: [Section; 2],
    de: [Section; 2],
    dc: [Section; 2],
    drive: Smooth,
    mix: Fade,
    kind: usize,
}

impl Warmth {
    pub fn new(sr: f32) -> Self {
        let os = Os2::new();
        let pre = Coefs::low_shelf(sr, 120.0, 0.7, 6.0);
        let de = Coefs::low_shelf(sr, 120.0, 0.7, -6.0);
        let dc = Coefs::high_pass(sr, 8.0, FRAC_1_SQRT_2);
        Warmth {
            os: [os.clone(), os],
            pre: [Section::new(pre), Section::new(pre)],
            de: [Section::new(de), Section::new(de)],
            dc: [Section::new(dc), Section::new(dc)],
            drive: Smooth::new(1.0, coef(sr, 30.0)),
            mix: Fade::new(0.0, sr, 30.0),
            kind: 0,
        }
    }

    pub fn reset(&mut self) {
        for o in self.os.iter_mut() {
            o.reset();
        }
        for s in self
            .pre
            .iter_mut()
            .chain(self.de.iter_mut())
            .chain(self.dc.iter_mut())
        {
            s.reset();
        }
    }

    pub fn jump(&mut self, s: &WarmthSettings) {
        self.drive.v = Self::drive_gain(s.amount);
        self.mix.set(if s.amount > 0.001 { 1.0 } else { 0.0 });
        self.kind = s.kind;
    }

    fn drive_gain(amount: f32) -> f32 {
        niruaudio::dsp::db_to_gain(10.0 * amount)
    }

    pub fn process(&mut self, s: &WarmthSettings, l: &mut [f64], r: &mut [f64]) {
        let on = s.amount > 0.001;
        if !on && self.mix.v <= 0.0 {
            // The oversampler still runs, so the delay never changes.
            for i in 0..l.len() {
                l[i] = self.os[0].bypass(l[i] as f32) as f64;
                r[i] = self.os[1].bypass(r[i] as f32) as f64;
            }
            return;
        }
        if s.kind != self.kind {
            self.kind = s.kind;
        }
        let kind = self.kind;
        let dt = Self::drive_gain(s.amount);
        for i in 0..l.len() {
            let d = self.drive.next(dt);
            let f = self.mix.next(if on { 1.0 } else { 0.0 });
            let inv = 1.0 / d;
            for (c, x) in [(0usize, &mut l[i]), (1, &mut r[i])] {
                let xin = *x as f32;
                let y = match kind {
                    0 => self.os[c].process(xin, |v| {
                        // Tube: bias 0.18 (the offset taken back out).
                        let b = 0.18;
                        v + ((soft_tanh(v * d + b) - soft_tanh(b)) * inv - v) * f
                    }),
                    1 => self.os[c].process(xin, |v| {
                        // Console: a soft cubic that only bends the loud parts.
                        let u = (v * d * 0.7).clamp(-1.5, 1.5);
                        v + ((u - u * u * u * (4.0 / 27.0)) * inv / 0.7 - v) * f
                    }),
                    _ => {
                        // Transformer: the lows are lifted into the curve
                        // (so they saturate first) and taken back after.
                        let e = self.pre[c].tick(xin as f64) as f32;
                        let y = self.os[c].process(e, |v| {
                            let b = 0.06;
                            v + ((soft_tanh(v * d + b) - soft_tanh(b)) * inv - v) * f
                        });
                        self.de[c].tick(y as f64) as f32
                    }
                };
                // The offset curves make DC: blocked, faded with the stage.
                let yd = self.dc[c].tick(y as f64) as f32;
                *x = (y + (yd - y) * f) as f64;
            }
        }
    }
}

// ---------------------------------------------------------------- tape

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapeSettings {
    /// 0..1.
    pub amount: f32,
    /// 0 cassette, 1 7.5 ips, 2 15 ips, 3 30 ips.
    pub speed: usize,
    /// 0 ferric, 1 chrome, 2 metal, 3 studio reel, 4 hot reel.
    pub formula: usize,
    /// Wow and flutter scale (0..2).
    pub wow: f32,
    /// Hiss level in dBFS (None: off).
    pub hiss_db: Option<f32>,
}

/// The base delay of the wow and flutter line (seconds); always there.
pub const TAPE_DELAY_S: f32 = 0.003;

/// A tape machine: record emphasis into a soft saturating curve (the
/// highs saturate first, as on tape), playback de-emphasis, the head
/// bump and its dip, the high frequency loss of the speed and
/// formulation, wow and flutter on a modulated delay, optional hiss.
/// The amount scales everything, from barely there to an obvious old
/// machine.
pub struct Tape {
    sr: f32,
    os: [Os2; 2],
    pre: [Section; 2],
    de: [Section; 2],
    eq: [[Section; 4]; 2],
    dc: [Section; 2],
    line: [Vec<f32>; 2],
    pos: usize,
    base: f32,
    wow_ph: f64,
    drift: f32,
    flutter: [Section; 1],
    noise: Noise,
    hiss_f: [Section; 2],
    mix: Fade,
    drive: Smooth,
    cur: Option<(usize, usize, i32)>,
    eq_amt: Glide,
    /// The top's two low-pass sections at 0.45 x the rate, ticking (and
    /// thrown away) while the corner is above that and the real ones pass
    /// the signal unchanged: when the corner comes down into the band,
    /// they take over warm instead of ringing from silence (a click the
    /// gate found). The output while they shadow is unchanged, bit for bit.
    shadow: [[Section; 2]; 2],
    /// The real sections filter (the corner is in the band).
    lp_live: bool,
}

impl Tape {
    pub fn new(sr: f32) -> Self {
        let base = (TAPE_DELAY_S * sr).round();
        let n = (base as usize) * 2 + 8;
        let os = Os2::new();
        let fl = Coefs::low_pass(sr, 12.0, FRAC_1_SQRT_2);
        let hiss = Coefs::high_pass(sr, 1200.0, 0.5);
        let mut t = Tape {
            sr,
            os: [os.clone(), os],
            pre: [Section::default(); 2],
            de: [Section::default(); 2],
            eq: [[Section::default(); 4]; 2],
            dc: [Section::new(Coefs::high_pass(sr, 6.0, FRAC_1_SQRT_2)); 2],
            line: [vec![0.0; n], vec![0.0; n]],
            pos: 0,
            base,
            wow_ph: 0.0,
            drift: 0.0,
            flutter: [Section::new(fl)],
            noise: Noise::new(0x7a9e_1234),
            hiss_f: [Section::new(hiss), Section::new(hiss)],
            mix: Fade::new(0.0, sr, 30.0),
            drive: Smooth::new(1.0, coef(sr, 30.0)),
            cur: None,
            eq_amt: Glide::new(0.0, sr),
            shadow: [[Section::default(); 2]; 2],
            lp_live: false,
        };
        t.design(&TapeSettings::default(), 0.0);
        t
    }

    /// The constant delay of the stage in samples (reported as latency).
    pub fn latency(&self) -> usize {
        self.base as usize
    }

    pub fn reset(&mut self) {
        for o in self.os.iter_mut() {
            o.reset();
        }
        for ch in 0..2 {
            self.pre[ch].reset();
            self.de[ch].reset();
            self.dc[ch].reset();
            self.hiss_f[ch].reset();
            for s in self.eq[ch].iter_mut() {
                s.reset();
            }
            for s in self.shadow[ch].iter_mut() {
                s.reset();
            }
            self.line[ch].fill(0.0);
        }
        self.flutter[0].reset();
        self.pos = 0;
        self.wow_ph = 0.0;
        self.drift = 0.0;
    }

    /// Head bump frequency, high frequency corner and headroom (dB) of a
    /// speed and formulation.
    pub fn character(speed: usize, formula: usize) -> (f32, f32, f32) {
        let (bump, hf) = match speed {
            0 => (60.0, 12500.0),
            1 => (38.0, 16000.0),
            2 => (55.0, 21000.0),
            _ => (105.0, 26000.0),
        };
        let (hf_scale, headroom) = match formula {
            0 => (0.82, -2.0),
            1 => (1.0, 0.0),
            2 => (1.12, 3.0),
            3 => (1.0, 1.0),
            _ => (0.95, 4.0),
        };
        (bump, hf * hf_scale, headroom)
    }

    fn design(&mut self, s: &TapeSettings, amt: f32) {
        let sr = self.sr;
        let (bump, hf, _) = Self::character(s.speed, s.formula);
        let slow = if s.speed == 0 { 1.6 } else { 1.0 };
        let emph = 3.0 + 3.0 * slow;
        let pre = Coefs::high_shelf(sr, 3500.0, 0.6, emph * amt.min(1.0).sqrt());
        let de = Coefs::high_shelf(sr, 3500.0, 0.6, -emph * amt.min(1.0).sqrt());
        let bump_c = peaking(sr, bump, 1.1, 2.2 * slow * amt);
        let dip_c = peaking(sr, bump * 2.3, 1.0, -0.9 * slow * amt);
        // The top: from far above the band at amount 0 to the machine's corner.
        let corner = (sr * 0.49).min(30000.0);
        let f = (corner.ln() + (hf.min(corner).ln() - corner.ln()) * amt.min(1.0)).exp();
        let live = f < sr * 0.45;
        let lp = |f: f32| {
            (
                Coefs::low_pass(sr, f, 0.54),
                Coefs::low_pass(sr, (f * 1.3).min(sr * 0.45), 1.2),
            )
        };
        let (lp1, lp2) = if live {
            lp(f)
        } else {
            (Coefs::IDENTITY, Coefs::IDENTITY)
        };
        let (sh1, sh2) = lp(sr * 0.45);
        for ch in 0..2 {
            self.pre[ch].c = pre;
            self.de[ch].c = de;
            self.eq[ch][0].c = bump_c;
            self.eq[ch][1].c = dip_c;
            if live && !self.lp_live {
                // The shadows take over with their state.
                self.eq[ch][2] = self.shadow[ch][0];
                self.eq[ch][3] = self.shadow[ch][1];
            } else if !live && self.lp_live {
                self.shadow[ch][0] = self.eq[ch][2];
                self.shadow[ch][1] = self.eq[ch][3];
            }
            self.eq[ch][2].c = lp1;
            self.eq[ch][3].c = lp2;
            self.shadow[ch][0].c = sh1;
            self.shadow[ch][1].c = sh2;
        }
        self.lp_live = live;
    }

    pub fn jump(&mut self, s: &TapeSettings) {
        self.eq_amt.v = s.amount;
        self.design(s, s.amount);
        self.cur = Some((s.speed, s.formula, (s.amount * 1000.0) as i32));
        self.drive.v = Self::drive_gain(s);
        self.mix.set(if s.amount > 0.001 { 1.0 } else { 0.0 });
    }

    fn drive_gain(s: &TapeSettings) -> f32 {
        let (_, _, headroom) = Self::character(s.speed, s.formula);
        niruaudio::dsp::db_to_gain(s.amount * 12.0 - headroom * s.amount)
    }

    pub fn process(&mut self, s: &TapeSettings, l: &mut [f64], r: &mut [f64]) {
        let on = s.amount > 0.001;
        let moving = self.eq_amt.step(s.amount);
        let key = (s.speed, s.formula, (self.eq_amt.v * 1000.0) as i32);
        if moving || self.cur != Some(key) {
            let a = self.eq_amt.v;
            self.design(s, a);
            self.cur = Some(key);
        }
        let n = self.line[0].len();
        let dt = Self::drive_gain(s);
        let sr = self.sr as f64;
        let slow = if s.speed == 0 { 2.0 } else { 1.0 };
        // Pitch deviation (fraction) to delay swing in samples.
        let wow_dev = 0.0012 * slow * (s.amount * s.wow) as f64;
        let wow_f = 0.55;
        let wow_amp = wow_dev / (std::f64::consts::TAU * wow_f) * sr;
        let flut_amp =
            0.0005 * slow * (s.amount * s.wow) as f64 / (std::f64::consts::TAU * 9.0) * sr;
        let hiss = s
            .hiss_db
            .map(|d| niruaudio::dsp::db_to_gain(d) * 3.0)
            .unwrap_or(0.0);
        let active = on || self.mix.v > 0.0;
        if !active {
            // Off: the resampler's plain delay and the line's base delay.
            let base = self.base as usize;
            for i in 0..l.len() {
                let dpos = self.pos;
                for (ch, x) in [(0usize, &mut l[i]), (1, &mut r[i])] {
                    let v = self.os[ch].bypass(*x as f32);
                    self.line[ch][dpos] = v;
                    *x = self.line[ch][(dpos + n - base) % n] as f64;
                }
                self.pos = (dpos + 1) % n;
            }
            return;
        }
        for i in 0..l.len() {
            let f = self.mix.next(if on { 1.0 } else { 0.0 });
            let d = self.drive.next(dt);
            // Wow: a slow sine with drift; flutter: filtered noise.
            self.wow_ph += wow_f / sr;
            if self.wow_ph >= 1.0 {
                self.wow_ph -= 1.0;
            }
            self.drift += 0.00002 * (self.noise.next() - self.drift * 0.01);
            let fl = self.flutter[0].tick(self.noise.next() as f64) * 60.0;
            let wow = (self.wow_ph * std::f64::consts::TAU).sin() + 0.3 * self.drift as f64;
            let delay = if active {
                self.base as f64
                    + wow_amp * wow * f as f64
                    + flut_amp * fl.clamp(-2.0, 2.0) * f as f64
            } else {
                self.base as f64
            };
            let delay = delay.clamp(2.0, (n - 3) as f64);
            let dpos = self.pos;
            let x = [l[i], r[i]];
            let mut out = [0.0f64; 2];
            for ch in 0..2 {
                let mut v = x[ch];
                if active {
                    // The emphasis pair and the EQ go to the identity as
                    // the amount goes to 0; the curve fades with the stage.
                    let e = self.pre[ch].tick(v) as f32;
                    let y = self.os[ch].process(e, |u| {
                        let b = 0.04;
                        u + ((soft_tanh(u * d + b) - soft_tanh(b)) / d - u) * f
                    });
                    let y = self.de[ch].tick(y as f64);
                    let y = if self.lp_live {
                        cascade(&mut self.eq[ch], y)
                    } else {
                        let y2 = cascade(&mut self.eq[ch][..2], y);
                        let sh = self.shadow[ch][0].tick(y2);
                        self.shadow[ch][1].tick(sh);
                        cascade(&mut self.eq[ch][2..], y2)
                    };
                    let yd = self.dc[ch].tick(y);
                    v = y + (yd - y) * f as f64;
                    if hiss > 0.0 {
                        v +=
                            self.hiss_f[ch].tick(self.noise.next() as f64) * hiss as f64 * f as f64;
                    }
                } else {
                    // Keep the resampler's delay constant.
                    v = self.os[ch].bypass(v as f32) as f64;
                }
                self.line[ch][dpos] = v as f32;
                // A 4-point cubic read.
                let rp = dpos as f64 - delay;
                let rp = if rp < 0.0 { rp + n as f64 } else { rp };
                let i0 = rp.floor() as usize;
                let t = (rp - i0 as f64) as f32;
                let buf = &self.line[ch];
                let at = |k: usize| buf[(i0 + n + k - 1) % n];
                let (ym1, y0, y1, y2) = (at(0), at(1), at(2), at(3));
                let c1 = 0.5 * (y1 - ym1);
                let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
                let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
                out[ch] = (((c3 * t + c2) * t + c1) * t + y0) as f64;
            }
            self.pos = (dpos + 1) % n;
            l[i] = out[0];
            r[i] = out[1];
        }
    }
}

// ---------------------------------------------------------------- M/S EQ

/// One channel of the M/S EQ: a low shelf, a bell and a high shelf.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MsBand {
    pub low_freq: f32,
    pub low_db: f32,
    pub bell_freq: f32,
    pub bell_db: f32,
    pub high_freq: f32,
    pub high_db: f32,
}

impl Default for MsBand {
    fn default() -> Self {
        MsBand {
            low_freq: 100.0,
            low_db: 0.0,
            bell_freq: 1000.0,
            bell_db: 0.0,
            high_freq: 10000.0,
            high_db: 0.0,
        }
    }
}

/// The M/S EQ (0.15): its own ON switch, off by default; off, it does
/// not touch the audio at all.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MsSettings {
    pub on: bool,
    pub mid: MsBand,
    pub side: MsBand,
    /// The side's low cut (24 dB/oct); 0 or below 10.5 Hz: off.
    pub side_cut: f32,
}

/// The bell's width (about 1.5 octaves).
pub const MS_BELL_Q: f32 = 0.9;

/// The sections of one channel: low shelf, bell, high shelf, then (the
/// side only) the low cut's two.
pub fn ms_design(b: &MsBand, cut: f32, sr: f32) -> [Coefs; 5] {
    let mut c = [Coefs::IDENTITY; 5];
    c[0] = shelf_low(sr, b.low_freq, 0.7, b.low_db);
    c[1] = peaking(sr, b.bell_freq, MS_BELL_Q, b.bell_db);
    c[2] = shelf_high(sr, b.high_freq, 0.7, b.high_db);
    if cut > 10.5 {
        let f = cut.min(sr * 0.2);
        c[3] = Coefs::high_pass(sr, f, 0.541_196_1);
        c[4] = Coefs::high_pass(sr, f, 1.306_563);
    }
    c
}

/// A channel's magnitude in dB at `f` (the curve display).
pub fn ms_response_db(b: &MsBand, cut: f32, sr: f32, f: f32) -> f32 {
    let mut m = 1.0f64;
    for s in ms_design(b, cut, sr).iter() {
        m *= s.mag2(sr, f);
    }
    (10.0 * m.max(1e-30).log10()) as f32
}

pub struct MsEq {
    sr: f32,
    /// Mid, side.
    s: [[Section; 5]; 2],
    cur: [Glide; 13],
    designed: Option<MsSettings>,
    fade: Fade,
}

impl MsEq {
    pub fn new(sr: f32) -> Self {
        let mut e = MsEq {
            sr,
            s: [[Section::default(); 5]; 2],
            cur: [Glide::new(0.0, sr); 13],
            designed: None,
            fade: Fade::new(0.0, sr, 30.0),
        };
        e.jump(&MsSettings::default());
        e
    }

    fn pack(s: &MsSettings) -> [f32; 13] {
        let (m, d) = (&s.mid, &s.side);
        [
            m.low_freq.ln(),
            m.low_db,
            m.bell_freq.ln(),
            m.bell_db,
            m.high_freq.ln(),
            m.high_db,
            d.low_freq.ln(),
            d.low_db,
            d.bell_freq.ln(),
            d.bell_db,
            d.high_freq.ln(),
            d.high_db,
            s.side_cut.max(10.0).ln(),
        ]
    }

    fn design(&mut self, t: MsSettings) {
        if self.designed == Some(t) {
            return;
        }
        let m = ms_design(&t.mid, 0.0, self.sr);
        let d = ms_design(&t.side, t.side_cut, self.sr);
        for (sec, c) in self.s[0].iter_mut().zip(m) {
            sec.c = c;
        }
        for (sec, c) in self.s[1].iter_mut().zip(d) {
            sec.c = c;
        }
        self.designed = Some(t);
    }

    pub fn reset(&mut self) {
        for ch in self.s.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
    }

    pub fn jump(&mut self, s: &MsSettings) {
        for (g, v) in self.cur.iter_mut().zip(Self::pack(s)) {
            g.v = v;
        }
        self.fade.set(if s.on { 1.0 } else { 0.0 });
        self.design(*s);
    }

    /// A chunk in place.
    pub fn process(&mut self, s: &MsSettings, l: &mut [f64], r: &mut [f64]) {
        if !s.on && self.fade.v <= 0.0 {
            return;
        }
        let p = Self::pack(s);
        let mut moving = false;
        for (g, v) in self.cur.iter_mut().zip(p) {
            moving |= g.step(v);
        }
        if moving {
            let c = &self.cur;
            let band = |o: usize| MsBand {
                low_freq: c[o].v.exp(),
                low_db: c[o + 1].v,
                bell_freq: c[o + 2].v.exp(),
                bell_db: c[o + 3].v,
                high_freq: c[o + 4].v.exp(),
                high_db: c[o + 5].v,
            };
            let cut = c[12].v.exp();
            let g = MsSettings {
                on: s.on,
                mid: band(0),
                side: band(6),
                side_cut: if s.side_cut > 10.5 || cut > 10.5 {
                    cut.max(10.6)
                } else {
                    0.0
                },
            };
            self.design(g);
        } else {
            self.design(*s);
        }
        for i in 0..l.len() {
            let f = self.fade.next(if s.on { 1.0 } else { 0.0 }) as f64;
            let m = 0.5 * (l[i] + r[i]);
            let sd = 0.5 * (l[i] - r[i]);
            let m2 = cascade(&mut self.s[0], m);
            let s2 = cascade(&mut self.s[1], sd);
            let m = m + (m2 - m) * f;
            let sd = sd + (s2 - sd) * f;
            l[i] = m + sd;
            r[i] = m - sd;
        }
    }
}

// ---------------------------------------------------------------- stereo

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StereoSettings {
    /// Side gain (1 unchanged).
    pub side: f32,
    /// Mono below this frequency; 0 off.
    pub mono_below: f32,
    pub side_air_db: f32,
}

/// Width in mid/side, mono below a frequency (the side through a
/// Linkwitz-Riley high-pass, the mid through the matching all-pass, as
/// NIRUMASTER) and air on the sides only.
pub struct Stereo {
    sr: f32,
    hp: [Section; 2],
    ap: Section,
    air: Section,
    mono: Fade,
    freq: Glide,
    designed: f32,
    side: Smooth,
    air_db: f32,
}

impl Stereo {
    pub fn new(sr: f32) -> Self {
        let mut s = Stereo {
            sr,
            hp: [Section::default(); 2],
            ap: Section::default(),
            air: Section::default(),
            mono: Fade::new(0.0, sr, 30.0),
            freq: Glide::new(100f32.ln(), sr),
            designed: 0.0,
            side: Smooth::new(1.0, coef(sr, 20.0)),
            air_db: 0.0,
        };
        s.design(100.0);
        s
    }

    fn design(&mut self, f: f32) {
        if (f - self.designed).abs() > 0.01 {
            let c = Coefs::high_pass(self.sr, f, FRAC_1_SQRT_2);
            self.hp[0].c = c;
            self.hp[1].c = c;
            self.ap.c = Coefs::all_pass(self.sr, f, FRAC_1_SQRT_2);
            self.designed = f;
        }
    }

    pub fn reset(&mut self) {
        self.hp[0].reset();
        self.hp[1].reset();
        self.ap.reset();
        self.air.reset();
    }

    pub fn jump(&mut self, s: &StereoSettings) {
        self.side.v = s.side;
        let on = s.mono_below > 20.5;
        self.mono.set(if on { 1.0 } else { 0.0 });
        if on {
            self.freq.v = s.mono_below.ln();
            self.design(s.mono_below);
        }
    }

    pub fn process(&mut self, s: &StereoSettings, l: &mut [f64], r: &mut [f64]) {
        let on = s.mono_below > 20.5;
        if on && self.freq.step(s.mono_below.ln()) {
            self.design(self.freq.v.exp());
        }
        if (s.side_air_db - self.air_db).abs() > 0.01 {
            self.air_db += (s.side_air_db - self.air_db) * 0.3;
            if (s.side_air_db - self.air_db).abs() < 0.02 {
                self.air_db = s.side_air_db;
            }
            self.air.c = shelf_high(self.sr, 9000.0, 0.7, self.air_db);
        }
        let mono_idle = !on && self.mono.v <= 0.0;
        for i in 0..l.len() {
            let w = self.side.next(s.side) as f64;
            let m = 0.5 * (l[i] + r[i]);
            let mut sd = 0.5 * (l[i] - r[i]);
            let mut mid = m;
            if !mono_idle {
                let f = self.mono.next(if on { 1.0 } else { 0.0 }) as f64;
                let hs = cascade(&mut self.hp, sd);
                let am = self.ap.tick(m);
                sd += (hs - sd) * f;
                mid += (am - mid) * f;
            }
            sd = self.air.tick(sd) * w;
            l[i] = mid + sd;
            r[i] = mid - sd;
        }
    }
}

// ---------------------------------------------------------------- soft clip

/// A soft clipper at twice the sample rate that rounds off the
/// sharpest peaks just under the ceiling, so the limiter has less to do.
/// Amount 0 passes everything (the resampling still runs, so the delay
/// never changes).
pub struct SoftClip {
    os: [Os2; 2],
    mix: Fade,
}

impl SoftClip {
    pub fn new(sr: f32) -> Self {
        let os = Os2::new();
        SoftClip {
            os: [os.clone(), os],
            mix: Fade::new(0.0, sr, 30.0),
        }
    }

    pub fn reset(&mut self) {
        self.os[0].reset();
        self.os[1].reset();
    }

    pub fn jump(&mut self, amount: f32) {
        self.mix.set(if amount > 0.001 { 1.0 } else { 0.0 });
    }

    /// `ceiling` linear; the knee starts up to 6 dB below it.
    pub fn process(&mut self, amount: f32, ceiling: f32, l: &mut [f32], r: &mut [f32]) {
        let on = amount > 0.001;
        if !on && self.mix.v <= 0.0 {
            for i in 0..l.len() {
                l[i] = self.os[0].bypass(l[i]);
                r[i] = self.os[1].bypass(r[i]);
            }
            return;
        }
        // The clip level sits a little above the ceiling: the limiter
        // catches what the band limited result puts over it.
        let top = ceiling * 1.06;
        let knee = top * niruaudio::dsp::db_to_gain(-6.0 * amount.clamp(0.0, 1.0));
        let span = (top - knee).max(1e-6);
        let clip = move |v: f32| {
            let a = v.abs();
            if a <= knee {
                v
            } else {
                let y = knee + span * soft_tanh((a - knee) / span);
                y.copysign(v)
            }
        };
        for i in 0..l.len() {
            let f = self.mix.next(if on { 1.0 } else { 0.0 });
            for (c, x) in [(0usize, &mut l[i]), (1, &mut r[i])] {
                let xin = *x;
                let y = self.os[c].process(xin, |v| v + (clip(v) - v) * f);
                *x = y;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sr: f32, f: f32, amp: f32, n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| (amp * (std::f32::consts::TAU * f * i as f32 / sr).sin()) as f64)
            .collect()
    }

    fn rms(x: &[f64]) -> f64 {
        (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn run<F: FnMut(&mut [f64], &mut [f64])>(l: &mut [f64], r: &mut [f64], mut f: F) {
        for (a, b) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            f(a, b);
        }
    }

    #[test]
    fn tone_eq_is_flat_at_defaults() {
        let t = ToneSettings::default();
        for f in [20.0, 100.0, 1000.0, 10000.0, 20000.0] {
            assert!(tone_response_db(&t, 48000.0, f).abs() < 1e-3, "{f}");
        }
    }

    #[test]
    fn tone_eq_shelves_do_what_they_say() {
        let t = ToneSettings {
            low_db: 3.0,
            high_db: -2.0,
            ..Default::default()
        };
        let lo = tone_response_db(&t, 48000.0, 25.0);
        let hi = tone_response_db(&t, 48000.0, 19000.0);
        assert!((lo - 3.0).abs() < 0.3, "{lo}");
        assert!((hi + 2.0).abs() < 0.3, "{hi}");
        let cut = ToneSettings {
            lowcut: 40.0,
            ..Default::default()
        };
        assert!(tone_response_db(&cut, 48000.0, 20.0) < -20.0);
        assert!(tone_response_db(&cut, 48000.0, 200.0).abs() < 0.2);
    }

    #[test]
    fn dyn_eq_cuts_a_band_that_jumps_out() {
        let sr = 48000.0;
        let n = 96000;
        let mut eq = DynEq::new(sr);
        let s = DynSettings {
            mud_freq: 300.0,
            mud_depth: 0.0,
            mud_static: 0.0,
            res_freq: 3500.0,
            res_depth: 6.0,
            deess_freq: 7000.0,
            deess_depth: 0.0,
            deess_mode: 0,
        };
        // A steady bed with a 3.5 kHz burst in the second half.
        let bed = tone(sr, 200.0, 0.3, n);
        let burst = tone(sr, 3500.0, 0.3, n);
        let mut l: Vec<f64> = bed
            .iter()
            .zip(burst.iter())
            .enumerate()
            .map(|(i, (a, b))| a + if i > n / 2 { *b } else { 0.0 })
            .collect();
        let mut r = l.clone();
        run(&mut l, &mut r, |a, b| eq.process(&s, a, b));
        assert!(eq.peak_gr[1] > 1.0, "{:?}", eq.peak_gr);
        assert!(eq.peak_gr[0] < 0.01 && eq.peak_gr[2] < 0.01);
    }

    #[test]
    fn multiband_off_is_transparent_and_on_sums_flat() {
        let sr = 48000.0;
        let mut mb = Multiband::new(sr);
        let off = MbSettings {
            amount: [0.0; 3],
            xlow: 150.0,
            xhigh: 4000.0,
            ..Default::default()
        };
        mb.jump(&off);
        let x = tone(sr, 1000.0, 0.5, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut l, &mut r, |a, b| mb.process(&off, None, a, b));
        assert_eq!(l, x);
        // On with a steady tone: nothing sticks out, so no reduction and
        // the level is the same (the split sums to an all-pass).
        let on = MbSettings {
            amount: [0.5; 3],
            ..off
        };
        let mut mb = Multiband::new(sr);
        mb.jump(&on);
        let x = tone(sr, 1000.0, 0.5, 48000 * 4);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut l, &mut r, |a, b| mb.process(&on, None, a, b));
        let g = rms(&l[48000 * 3..]) / rms(&x[48000 * 3..]);
        assert!((g - 1.0).abs() < 0.02, "{g} {:?}", mb.peak_gr);
    }

    #[test]
    fn glue_compresses_loud_parts_only() {
        let sr = 48000.0;
        let s = GlueSettings {
            amount: 0.6,
            ratio: 2.0,
            attack_ms: 10.0,
            release_ms: 0.0,
            mix: 1.0,
        };
        let mut quiet = Glue::new(sr);
        quiet.jump(&s);
        let x = tone(sr, 1000.0, 0.02, 48000);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut l, &mut r, |a, b| quiet.process(&s, a, b));
        assert!(quiet.peak_gr < 0.01, "{}", quiet.peak_gr);
        let mut loud = Glue::new(sr);
        loud.jump(&s);
        let x = tone(sr, 1000.0, 0.7, 48000);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut l, &mut r, |a, b| loud.process(&s, a, b));
        assert!(loud.peak_gr > 3.0, "{}", loud.peak_gr);
    }

    #[test]
    fn warmth_adds_harmonics_and_keeps_quiet_level() {
        let sr = 48000.0;
        for kind in 0..3 {
            let s = WarmthSettings { amount: 0.8, kind };
            let mut w = Warmth::new(sr);
            w.jump(&s);
            let x = tone(sr, 100.0, 0.01, 48000);
            let (mut l, mut r) = (x.clone(), x.clone());
            run(&mut l, &mut r, |a, b| w.process(&s, a, b));
            let g = rms(&l[24000..]) / rms(&x[24000..]);
            assert!((g - 1.0).abs() < 0.05, "kind {kind}: {g}");
        }
    }

    #[test]
    fn tape_at_zero_is_a_pure_delay() {
        let sr = 48000.0;
        let s = TapeSettings {
            amount: 0.0,
            speed: 2,
            formula: 3,
            wow: 1.0,
            hiss_db: None,
        };
        let mut t = Tape::new(sr);
        t.jump(&s);
        let x = tone(sr, 1000.0, 0.5, 9600);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut l, &mut r, |a, b| t.process(&s, a, b));
        let g = rms(&l[4800..]) / rms(&x[4800..]);
        assert!((g - 1.0).abs() < 0.02, "{g}");
    }

    #[test]
    fn tape_softens_the_top_and_bumps_the_low() {
        let sr = 48000.0;
        let s = TapeSettings {
            amount: 1.0,
            speed: 0,
            formula: 0,
            wow: 0.0,
            hiss_db: None,
        };
        let level = |f: f32| {
            let mut t = Tape::new(sr);
            t.jump(&s);
            let x = tone(sr, f, 0.05, 48000);
            let (mut l, mut r) = (x.clone(), x.clone());
            run(&mut l, &mut r, |a, b| t.process(&s, a, b));
            20.0 * (rms(&l[24000..]) / rms(&x[24000..])).log10()
        };
        let low = level(60.0);
        let mid = level(1000.0);
        let top = level(14000.0);
        assert!(low > mid + 1.0, "bump {low} vs {mid}");
        assert!(top < mid - 4.0, "top {top} vs {mid}");
    }

    #[test]
    fn mono_below_removes_low_side() {
        let sr = 48000.0;
        let s = StereoSettings {
            side: 1.0,
            mono_below: 150.0,
            side_air_db: 0.0,
        };
        let mut st = Stereo::new(sr);
        st.jump(&s);
        let x = tone(sr, 50.0, 0.5, 48000);
        let mut l = x.clone();
        let mut r: Vec<f64> = x.iter().map(|v| -v).collect();
        run(&mut l, &mut r, |a, b| st.process(&s, a, b));
        let side: Vec<f64> = l.iter().zip(r.iter()).map(|(a, b)| 0.5 * (a - b)).collect();
        assert!(rms(&side[24000..]) < 0.02, "{}", rms(&side[24000..]));
    }

    #[test]
    fn soft_clip_keeps_peaks_near_the_ceiling() {
        let sr = 48000.0;
        let mut c = SoftClip::new(sr);
        c.jump(1.0);
        let x: Vec<f32> = tone(sr, 100.0, 2.0, 9600)
            .iter()
            .map(|v| *v as f32)
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            c.process(1.0, 0.9, a, b);
        }
        let peak = l[4800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1.0 && peak > 0.8, "{peak}");
    }
}
