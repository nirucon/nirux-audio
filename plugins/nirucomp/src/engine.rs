//! The sound of NIRUCOMP, per sample:
//!
//! ```text
//! in ──┬──────────── look-ahead delay ──┬── gain (and Thick low band) ── makeup ── colour ──┬─ mix ── output
//!      │                                 └──────────────────── dry ─────────────────────────┘
//!      └─ key (input or sidechain) ─ high-pass ─ detector ─ curve ─ ballistics ─ punch ┘
//! ```
//!
//! The detector reads the undelayed key, so with look-ahead the reduction
//! is in place before a hit arrives. The gain computer and the ballistics
//! work in dB. Each character picks a detector, a knee, a release law and
//! a colour circuit (see NOTES.md). Every stage is a gain or a filter of
//! the input, so silence in gives silence out. Nothing here allocates
//! after `new`.
use crate::filter::Biquad;
use crate::params::*;
use niruaudio::dsp::{db_to_gain, time_coef, Shape};
use niruaudio::shared::AtomicF32;

/// Slots in `Shared::scope` for the display.
pub mod scope {
    /// The next history column (it scrolls from there).
    pub const POS: usize = 0;
    /// Bit 0: a sidechain is connected; bit 1: the key is the sidechain.
    pub const FLAGS: usize = 1;
    pub const LATENCY_MS: usize = 2;
    /// The loudest detector level of the last block (dBFS).
    pub const LEVEL_NOW: usize = 3;
    /// The deepest reduction of the last block (dB, positive).
    pub const GR_NOW: usize = 4;
    /// The auto makeup in use (dB).
    pub const AUTO_MK: usize = 5;
    pub const HIST_LEN: usize = 200;
    /// Input peak per column (dBFS).
    pub const IN: usize = 8;
    /// Output peak per column (dBFS).
    pub const OUT: usize = IN + HIST_LEN;
    /// Deepest reduction per column (dB, positive).
    pub const GR: usize = OUT + HIST_LEN;
    pub const LEN: usize = GR + HIST_LEN;
}

/// One history column lasts this long (200 columns: 4 s).
pub const COLUMN_S: f32 = 0.02;
/// Indices of the smoothed settings.
const S_THR: usize = 0;
const S_INV_R: usize = 1;
const S_KNEE: usize = 2;
const S_ALL_IN: usize = 3;
const S_MIX: usize = 4;
const S_MK: usize = 5;
const S_OUT: usize = 6;
const S_DRIVE: usize = 7;
const S_PUNCH: usize = 8;
const S_THICK: usize = 9;
const S_LINK: usize = 10;
const S_LEN: usize = 12;

/// The lowest level shown and used in dB maths.
pub const FLOOR_DB: f32 = -100.0;
/// Clean's detector holds each peak this long (longer than the gap
/// between the peaks of a 41 Hz note), so low notes do not make the gain
/// ripple at twice their frequency.
pub const CLEAN_HOLD_MS: f32 = 12.5;
/// RMS windows of the Opto and Tube detectors.
pub const OPTO_RMS_MS: f32 = 4.0;
pub const TUBE_RMS_MS: f32 = 10.0;
/// Where Thick splits the lows off.
pub const THICK_HZ: f32 = 120.0;
/// The auto makeup's averaging time.
pub const AUTO_MK_MS: f32 = 1500.0;
/// The most auto makeup gives.
pub const AUTO_MK_MAX_DB: f32 = 30.0;
/// Smash releases this many dB per release time, in a straight line.
pub const SMASH_DB_PER_RELEASE: f32 = 10.0;

/// log2 with an error below 3e-5 (copied from NIRUGATE's engine.rs, which
/// took it from NIRUVOC's chain.rs).
#[inline]
pub fn fast_log2(x: f32) -> f32 {
    let x = x.max(1e-30);
    let bits = x.to_bits();
    let e = ((bits >> 23) & 255) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let t = m - 1.0;
    e as f32
        + t * (1.441_825_1
            + t * (-0.708_674_9 + t * (0.415_397_8 + t * (-0.194_390_4 + t * 0.045_870_75))))
}

/// 2^x with a small error, for gains (copied from NIRUGATE's engine.rs).
#[inline]
pub fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    // floor without a library call: truncate, then step down for negatives.
    let t = x as i32;
    let i = if (t as f32) > x { t - 1 } else { t };
    let f = x - i as f32;
    let p = 1.0 + f * (0.695_976_1 + f * (0.224_554_5 + f * 0.079_440_24));
    f32::from_bits(((i + 127) as u32) << 23) * p
}

/// Amplitude in dB.
#[inline]
pub fn db_fast(x: f32) -> f32 {
    6.020_6 * fast_log2(x)
}

#[inline]
pub fn gain_fast(db: f32) -> f32 {
    fast_exp2(db * (1.0 / 6.020_6))
}

/// Samples of look-ahead for choice `k`.
pub fn lookahead_samples(sr: f32, k: usize) -> usize {
    (sr * LOOKAHEAD_MS[k.min(LOOKAHEAD_MS.len() - 1)] * 0.001).round() as usize
}

/// The knee a character really uses for the knee setting `knee`.
#[inline]
pub fn eff_knee(ch: usize, knee: f32) -> f32 {
    match ch {
        FET => knee * 0.5,
        OPTO => knee + 6.0,
        TUBE => knee + 12.0,
        SMASH => knee * 0.25,
        _ => knee,
    }
}

/// A quadratic soft knee of width `knee` centred on `over` = 0, then a
/// straight line of `slope` (the reduction in dB per dB over).
#[inline]
fn soft(over: f32, slope: f32, knee: f32) -> f32 {
    if over <= -knee * 0.5 {
        0.0
    } else if over >= knee * 0.5 {
        over * slope
    } else {
        let t = over + knee * 0.5;
        slope * t * t / (2.0 * knee)
    }
}

/// All-in over-compresses: past this many dB over the threshold the
/// output falls again, by `ALL_IN_DIP` dB per dB.
pub const ALL_IN_AT: f32 = 6.0;
pub const ALL_IN_DIP: f32 = 0.3;
/// All-in's ratio is at least this.
pub const ALL_IN_RATIO: f32 = 20.0;

/// The static curve: gain reduction (dB, positive) for a detector level
/// `over` dB above the threshold. `inv_ratio` is 1 / ratio.
#[inline]
pub fn curve_gr(ch: usize, over: f32, inv_ratio: f32, knee: f32, all_in: f32) -> f32 {
    let k = eff_knee(ch, knee);
    let mut gr = soft(over, 1.0 - inv_ratio, k);
    if all_in > 0.0 {
        gr += all_in * ALL_IN_DIP * soft(over - ALL_IN_AT, 1.0, 6.0);
    }
    gr
}

/// The static curve with plain settings (for the display and tests).
pub fn static_gr(ch: usize, over: f32, ratio: f32, knee: f32, all_in: bool) -> f32 {
    let r = if all_in {
        ratio.max(ALL_IN_RATIO)
    } else {
        ratio
    };
    curve_gr(ch, over, 1.0 / r.max(1.0), knee, all_in as u8 as f32)
}

/// A peak follower that holds each peak for `hold` samples, then decays
/// (copied from NIRUGATE's engine.rs). A new peak within 1.5 dB of the
/// held one renews the hold.
#[inline]
fn peak_hold(env: &mut f32, count: &mut u32, x: f32, hold: u32, decay: f32) {
    if x >= *env {
        *env = x;
        *count = hold;
    } else if x >= 0.84 * *env && hold > 0 {
        *count = hold;
    } else if *count > 0 {
        *count -= 1;
    } else {
        *env = x.max(*env * decay);
    }
}

/// The colour circuit of a character: (input gain, even-harmonic bias).
/// The shaper is `sat(u + e u^2) / k` with `u = k x`: unity gain for small
/// signals, a smooth cubic ceiling for big ones.
#[inline]
fn colour_shape(ch: usize, drive: f32) -> (f32, f32) {
    match ch {
        FET => (0.3 + 1.7 * drive, 0.12),
        OPTO => (0.2 + 1.0 * drive, 0.08),
        TUBE => (0.3 + 1.5 * drive, 0.22),
        SMASH => (0.5 + 3.5 * drive, 0.04),
        _ => (0.15 + 0.7 * drive, 0.0),
    }
}

/// The shaper's output minus its input.
#[inline]
fn colour_diff(ch: usize, drive: f32, x: f32) -> f32 {
    let (k, e) = colour_shape(ch, drive);
    let u = (k * x).clamp(-1.5, 1.5);
    let v = u + e * u * u;
    let s = if v >= 1.0 {
        2.0 / 3.0
    } else if v <= -1.0 {
        -2.0 / 3.0
    } else {
        v - v * v * v * (1.0 / 3.0)
    };
    s / k - x
}

/// One channel's detector state.
#[derive(Clone, Copy, Default)]
struct Detector {
    env: f32,
    count: u32,
    ms: f32,
}

pub struct Engine {
    sr: f32,
    look_choice: usize,
    look: usize,
    delay: [Vec<f32>; 2],
    dpos: usize,
    key_hp: [Biquad; 2],
    hp_freq: f32,
    thick_lp: [Biquad; 2],
    det: [Detector; 2],
    /// The reduction now per channel (dB, positive), before Punch.
    pub gr: [f32; 2],
    /// A slow average of the reduction (auto release).
    avg: [f32; 2],
    /// Opto's cell memory (dB).
    mem: [f32; 2],
    // Punch envelopes.
    pf: f32,
    ps: f32,
    // Smoothed settings: two one-poles in a row (`S_*` index them), so
    // a jump becomes an S-curve without a corner.
    primed: bool,
    sm_a: [f32; S_LEN],
    sm_b: [f32; S_LEN],
    settled: bool,
    // Colour: the character fading out after a change, and DC blockers.
    char_now: usize,
    char_old: usize,
    fade: f32,
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    // Auto makeup: long averages of the power of the input, the
    // compressed signal, and the colour circuit's input and output.
    in_ms: f32,
    pre_ms: f32,
    sh_in_ms: f32,
    sh_out_ms: f32,
    mk_count: f32,
    /// The auto makeup gain in use and the colour level correction.
    pub auto_mk: f32,
    /// Static makeup starts at its level after a reset (no glide up from
    /// unity, so a render does not depend on how many blocks ran before).
    mk_fresh: bool,
    colour_mk: f32,
    /// What they glide to (so switching auto makeup or drive never steps).
    auto_mk_t: f32,
    colour_mk_t: f32,
    // Display history.
    col_len: usize,
    col_n: usize,
    col_in: f32,
    col_out: f32,
    col_gr: f32,
    hist_pos: usize,
    /// The deepest applied reduction of the last block, dB.
    pub reduction_db: f32,
    /// The loudest detector level of the last block, dBFS.
    pub level_db: f32,
    /// Multiband (0.16): the whole signal's input and output peaks and the
    /// other bands' reduction, shown with this band's (0 when single).
    pub ext: [f32; 3],
}

impl Engine {
    pub fn new(sr: f32, look_choice: usize) -> Self {
        let look = lookahead_samples(sr, look_choice);
        let max = lookahead_samples(sr, LOOKAHEAD_MS.len() - 1);
        let mut thick_lp = [Biquad::default(); 2];
        for f in thick_lp.iter_mut() {
            f.design(Shape::LowPass, sr, THICK_HZ, 0.707, 0.0);
        }
        Engine {
            sr,
            look_choice,
            look,
            // Room for the longest look-ahead, so `set_look` never allocates.
            delay: [vec![0.0; max + 1], vec![0.0; max + 1]],
            dpos: 0,
            key_hp: [Biquad::default(); 2],
            hp_freq: 0.0,
            thick_lp,
            det: [Detector::default(); 2],
            gr: [0.0; 2],
            avg: [0.0; 2],
            mem: [0.0; 2],
            pf: 0.0,
            ps: 0.0,
            primed: false,
            sm_a: [0.0; S_LEN],
            sm_b: [0.0; S_LEN],
            settled: false,
            char_now: 0,
            char_old: 0,
            fade: 1.0,
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            in_ms: 0.0,
            pre_ms: 0.0,
            sh_in_ms: 0.0,
            sh_out_ms: 0.0,
            mk_count: 0.0,
            auto_mk: 1.0,
            mk_fresh: true,
            colour_mk: 1.0,
            auto_mk_t: 1.0,
            colour_mk_t: 1.0,
            col_len: ((sr * COLUMN_S) as usize).max(1),
            col_n: 0,
            col_in: 0.0,
            col_out: 0.0,
            col_gr: 0.0,
            hist_pos: 0,
            reduction_db: 0.0,
            level_db: FLOOR_DB,
            ext: [0.0; 3],
        }
    }

    /// Take over another engine's detector and reduction (multiband
    /// switches: the incoming path starts where the outgoing one is,
    /// instead of from no reduction).
    pub fn take_state(&mut self, o: &Engine) {
        self.det = o.det;
        self.gr = o.gr;
        self.avg = o.avg;
        self.mem = o.mem;
        self.auto_mk = o.auto_mk;
        self.mk_fresh = false;
        self.auto_mk_t = o.auto_mk_t;
        self.in_ms = o.in_ms;
        self.pre_ms = o.pre_ms;
        self.mk_count = o.mk_count;
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn latency(&self) -> usize {
        self.look
    }

    pub fn look_choice(&self) -> usize {
        self.look_choice
    }

    /// Change the look-ahead (on reset only: the latency changes).
    /// No allocation: the delay has room for the longest.
    pub fn set_look(&mut self, choice: usize) {
        let choice = choice.min(LOOKAHEAD_MS.len() - 1);
        self.look_choice = choice;
        self.look = lookahead_samples(self.sr, choice).min(self.delay[0].len() - 1);
        self.dpos = 0;
    }

    pub fn reset(&mut self) {
        for d in self.delay.iter_mut() {
            d.fill(0.0);
        }
        self.dpos = 0;
        for f in self.key_hp.iter_mut().chain(self.thick_lp.iter_mut()) {
            f.reset();
        }
        self.det = [Detector::default(); 2];
        self.gr = [0.0; 2];
        self.avg = [0.0; 2];
        self.mem = [0.0; 2];
        self.pf = 0.0;
        self.ps = 0.0;
        self.primed = false;
        self.fade = 1.0;
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.in_ms = 0.0;
        self.pre_ms = 0.0;
        self.sh_in_ms = 0.0;
        self.sh_out_ms = 0.0;
        self.mk_count = 0.0;
        self.auto_mk = 1.0;
        self.mk_fresh = true;
        self.colour_mk = 1.0;
        self.auto_mk_t = 1.0;
        self.colour_mk_t = 1.0;
        self.col_n = 0;
        self.col_in = 0.0;
        self.col_out = 0.0;
        self.col_gr = 0.0;
        self.reduction_db = 0.0;
        self.level_db = FLOOR_DB;
    }

    /// Process a block in place.
    pub fn process(
        &mut self,
        v: &[f32],
        sidechain: Option<(&[f32], &[f32])>,
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let sr = self.sr;
        let n = l.len().min(r.len());
        let sc = sidechain.filter(|(a, b)| a.len() >= n && b.len() >= n);
        let ch = (v[CHARACTER].max(0.0) as usize).min(CHARACTERS.len() - 1);
        let keyed_sc = v[KEY_SOURCE] >= 0.5 && sc.is_some();
        let listen = v[KEY_LISTEN] >= 0.5;
        let auto_rel = v[AUTO_RELEASE] >= 0.5;
        let mk_mode = (v[AUTO_MAKEUP].round().max(0.0) as usize).min(MK_STATIC);
        let auto_mk = mk_mode == MK_RIDING;
        // Static: the reduction the curve gives a loud track's peaks, made
        // up once; it follows the settings, never the music.
        let static_mk = if mk_mode == MK_STATIC {
            let gr = static_gr(
                ch,
                STATIC_MK_REF_DB - v[THRESHOLD],
                v[RATIO],
                v[KNEE],
                v[ALL_IN] >= 0.5,
            );
            Some(db_to_gain(gr.min(AUTO_MK_MAX_DB)))
        } else {
            None
        };
        let all_in = v[ALL_IN] >= 0.5;

        // The key high-pass (designed only when it moves).
        let hp = v[KEY_HPF];
        let hp_on = hp > PARAMS[KEY_HPF].min + 0.5;
        if hp_on && hp != self.hp_freq {
            if self.hp_freq == 0.0 {
                self.key_hp[0].reset();
                self.key_hp[1].reset();
            }
            for f in self.key_hp.iter_mut() {
                f.design(Shape::HighPass, sr, hp, 0.707, 0.0);
            }
            self.hp_freq = hp;
        } else if !hp_on {
            self.hp_freq = 0.0;
        }

        // Targets.
        let ratio = if all_in {
            v[RATIO].max(ALL_IN_RATIO)
        } else {
            v[RATIO]
        };
        let t_thr = v[THRESHOLD];
        let t_inv_r = 1.0 / ratio.max(1.0);
        let t_knee = v[KNEE];
        let t_all_in = all_in as u8 as f32;
        let t_mix = v[MIX] * 0.01;
        let t_mk = db_to_gain(v[MAKEUP]);
        let t_out = db_to_gain(v[OUTPUT]);
        let t_drive = (v[DRIVE] * 0.01 + if all_in { 0.25 } else { 0.0 }).min(1.0);
        let t_punch = v[PUNCH] * 0.01;
        let t_thick = v[THICK] * 0.01;
        let t_link = v[LINK] * 0.01;
        let mut t = [0.0f32; S_LEN];
        t[S_THR] = t_thr;
        t[S_INV_R] = t_inv_r;
        t[S_KNEE] = t_knee;
        t[S_ALL_IN] = t_all_in;
        t[S_MIX] = t_mix;
        t[S_MK] = t_mk;
        t[S_OUT] = t_out;
        t[S_DRIVE] = t_drive;
        t[S_PUNCH] = t_punch;
        t[S_THICK] = t_thick;
        t[S_LINK] = t_link;
        // Settled: no per-sample smoothing until a setting moves.
        self.settled = self.primed
            && (0..S_LEN).all(|k| {
                let e = 1e-6 * (1.0 + t[k].abs());
                (t[k] - self.sm_a[k]).abs() <= e && (t[k] - self.sm_b[k]).abs() <= e
            });
        if self.settled {
            self.sm_a = t;
            self.sm_b = t;
        }
        if !self.primed {
            self.primed = true;
            self.sm_a = t;
            self.sm_b = t;
            self.settled = true;
            self.char_now = ch;
            self.char_old = ch;
        }
        if ch != self.char_now {
            // Fade the old colour out over 10 ms.
            self.char_old = self.char_now;
            self.char_now = ch;
            self.fade = 0.0;
        }
        let fade_step = 1.0 / (0.01 * sr);
        let sm = time_coef(sr, 10.0);

        // Ballistics.
        let att = time_coef(sr, v[ATTACK]);
        let rel_samples = (v[RELEASE] * 0.001 * sr).max(1.0);
        let rel = time_coef(sr, v[RELEASE]);
        let avg_c = time_coef(sr, 1000.0);
        let mem_up = time_coef(sr, 1200.0);
        let mem_dn = time_coef(sr, 2500.0);
        let smash_rate = SMASH_DB_PER_RELEASE / rel_samples;
        // Detectors.
        let hold = (CLEAN_HOLD_MS * 0.001 * sr) as u32;
        let decay = 1.0 - time_coef(sr, 3.0);
        let rms_c = time_coef(sr, if ch == OPTO { OPTO_RMS_MS } else { TUBE_RMS_MS });
        // Punch envelopes: fast follows each hit, slow lags it.
        let p_fast = time_coef(sr, 0.1);
        let p_slow = time_coef(sr, 12.0);
        let p_rel = time_coef(sr, 25.0);
        // Auto makeup.
        let mk_c = time_coef(sr, AUTO_MK_MS);
        let mk_max = db_to_gain(AUTO_MK_MAX_DB);
        let glide = time_coef(sr, 30.0);
        let dc_r = 1.0 - std::f32::consts::TAU * 8.0 / sr;

        let cap = self.look + 1;
        let mut block_gr = 0.0f32;
        let mut block_lvl = FLOOR_DB;
        for i in 0..n {
            // Smoothed settings (no zipper noise).
            if !self.settled {
                for k in 0..S_LEN {
                    self.sm_a[k] += sm * (t[k] - self.sm_a[k]);
                    self.sm_b[k] += sm * (self.sm_a[k] - self.sm_b[k]);
                }
            }
            let [thr_s, inv_r_s, knee_s, all_in_s, mix_s, mk_s, out_s, drive_s, punch_s, thick_s, link_s, _] =
                self.sm_b;

            let (xl, xr) = (l[i], r[i]);
            let (mut kl, mut kr) = match sc {
                Some((a, b)) if keyed_sc => (a[i], b[i]),
                _ => (xl, xr),
            };
            if hp_on {
                kl = self.key_hp[0].tick(kl);
                kr = self.key_hp[1].tick(kr);
            }

            // The look-ahead delay (it carries the key when listening, so
            // the latency stays the same).
            let (wl0, wr0) = if listen { (kl, kr) } else { (xl, xr) };
            let (dl, dr) = if self.look == 0 {
                (wl0, wr0)
            } else {
                self.delay[0][self.dpos] = wl0;
                self.delay[1][self.dpos] = wr0;
                let rp = if self.dpos + 1 >= cap {
                    0
                } else {
                    self.dpos + 1
                };
                self.dpos = rp;
                (self.delay[0][rp], self.delay[1][rp])
            };

            if listen {
                l[i] = dl * out_s;
                r[i] = dr * out_s;
                continue;
            }

            // Detector levels in dBFS (a steady sine reads its peak).
            let mut lv = [FLOOR_DB; 2];
            for (c, k) in [kl, kr].into_iter().enumerate() {
                let d = &mut self.det[c];
                // Every detector runs all the time, so a character change
                // does not start from a stale level.
                peak_hold(&mut d.env, &mut d.count, k.abs(), hold, decay);
                d.ms += rms_c * (k * k - d.ms);
                lv[c] = match ch {
                    CLEAN => db_fast(d.env),
                    OPTO | TUBE => 3.010_3 * fast_log2(2.0 * d.ms),
                    _ => db_fast(k.abs()),
                }
                .max(FLOOR_DB);
            }
            let loud = lv[0].max(lv[1]);
            block_lvl = block_lvl.max(loud);

            // Gain computer and ballistics per channel (once when linked).
            let linked = link_s > 0.999;
            let k_eff = eff_knee(ch, knee_s);
            for c in 0..(if linked { 1 } else { 2 }) {
                let own = if linked {
                    loud
                } else {
                    lv[c] + link_s * (loud - lv[c])
                };
                let over = own - thr_s;
                let target = if over <= -0.5 * k_eff {
                    0.0
                } else {
                    curve_gr(ch, over, inv_r_s, knee_s, all_in_s)
                };
                let g = &mut self.gr[c];
                if target > *g {
                    *g += att * (target - *g);
                } else {
                    // Program-dependent: a short peak lets go fast,
                    // reduction that has been held lets go slowly.
                    let f = if auto_rel {
                        let s = (self.avg[c] / g.max(0.1)).clamp(0.0, 1.0);
                        0.25 + 2.75 * s * s
                    } else {
                        1.0
                    };
                    match ch {
                        OPTO => {
                            // Two stages: fast down to the cell's memory,
                            // then slowly with it.
                            let tau = if *g > self.mem[c] + 0.05 {
                                rel_samples * 0.5 * f
                            } else {
                                rel_samples * 6.0 * f
                            };
                            *g += (target - *g) / (tau + 0.5);
                        }
                        SMASH => {
                            *g = (*g - smash_rate / f).max(target);
                        }
                        _ => {
                            let k = if auto_rel {
                                1.0 / (rel_samples * f + 0.5)
                            } else {
                                rel
                            };
                            *g += k * (target - *g);
                        }
                    }
                }
                let gv = *g;
                self.avg[c] += avg_c * (gv - self.avg[c]);
                let mc = if gv > self.mem[c] { mem_up } else { mem_dn };
                self.mem[c] += mc * (gv - self.mem[c]);
            }
            if linked {
                self.gr[1] = self.gr[0];
                self.avg[1] = self.avg[0];
                self.mem[1] = self.mem[0];
            }

            // Punch: hold the reduction off at the start of each hit.
            let punch = (punch_s + 0.35 * all_in_s).min(1.0);
            let mut hold_off = 1.0;
            if punch > 1e-4 {
                let k = kl.abs().max(kr.abs());
                self.pf += (if k > self.pf { p_fast } else { p_rel }) * (k - self.pf);
                self.ps += (if self.pf > self.ps { p_slow } else { p_rel }) * (self.pf - self.ps);
                let t = ((fast_log2(self.pf + 1e-9) - fast_log2(self.ps + 1e-9))
                    * (6.020_6 / 10.0))
                    .clamp(0.0, 1.0);
                hold_off = 1.0 - punch * t;
            } else {
                self.pf = 0.0;
                self.ps = 0.0;
            }
            let gra = [self.gr[0] * hold_off, self.gr[1] * hold_off];
            block_gr = block_gr.max(gra[0].max(gra[1]));

            // Gain, with the lows kept by Thick.
            let gl = gain_fast(-gra[0]);
            let gr_ = if linked { gl } else { gain_fast(-gra[1]) };
            let (mut wl, mut wr) = (dl * gl, dr * gr_);
            if thick_s > 1e-4 {
                let keep = 1.0 - thick_s;
                let lo_l = self.thick_lp[0].tick(dl);
                let lo_r = self.thick_lp[1].tick(dr);
                let hl = gain_fast(-gra[0] * keep);
                let hr = if linked {
                    hl
                } else {
                    gain_fast(-gra[1] * keep)
                };
                wl += (hl - gl) * lo_l;
                wr += (hr - gr_) * lo_r;
            } else {
                self.thick_lp[0].reset();
                self.thick_lp[1].reset();
            }

            // Auto makeup: the long-term power of the input over that of
            // the compressed signal. Silence leaves the ratio as it is.
            let p_in = 0.5 * (dl * dl + dr * dr);
            let p_pre = 0.5 * (wl * wl + wr * wr);
            if p_in > 1e-12 {
                self.mk_count += 1.0;
            }
            // A growing window at first (the last third of the time so far),
            // so it is right within a moment and forgets the first attack.
            let c = mk_c.max(3.0 / (self.mk_count + 3.0));
            self.in_ms += c * (p_in - self.in_ms);
            self.pre_ms += c * (p_pre - self.pre_ms);
            if self.in_ms < 1e-20 {
                self.in_ms = 0.0;
                self.pre_ms = 0.0;
                self.sh_in_ms = 0.0;
                self.sh_out_ms = 0.0;
                self.mk_count = 0.0;
            }
            // The ratio moves slowly: every 16 samples is plenty.
            let tick = i & 15 == 0;
            if auto_mk {
                if tick && self.pre_ms > 1e-15 && self.in_ms > 1e-14 {
                    self.auto_mk_t = (self.in_ms / self.pre_ms).sqrt().clamp(0.5, mk_max);
                }
            } else if let Some(g) = static_mk {
                self.auto_mk_t = g;
                if self.mk_fresh {
                    self.auto_mk = g;
                }
            } else {
                self.auto_mk_t = 1.0;
            }
            self.mk_fresh = false;
            self.auto_mk += glide * (self.auto_mk_t - self.auto_mk);
            let mk = mk_s * self.auto_mk;
            wl *= mk;
            wr *= mk;

            // Colour.
            if drive_s > 1e-5 || self.fade < 1.0 {
                let w = (drive_s * 4.0).min(1.0);
                let mut drive = drive_s;
                if ch == FET || ch == TUBE {
                    // These circuits colour more as they work harder.
                    drive = (drive * (0.6 + 0.4 * (gra[0] * (1.0 / 12.0)).min(1.0))).min(1.0);
                }
                let mut d = [colour_diff(ch, drive, wl), colour_diff(ch, drive, wr)];
                if self.fade < 1.0 {
                    let f = self.fade;
                    d[0] = f * d[0] + (1.0 - f) * colour_diff(self.char_old, drive, wl);
                    d[1] = f * d[1] + (1.0 - f) * colour_diff(self.char_old, drive, wr);
                    self.fade = (self.fade + fade_step).min(1.0);
                }
                // Block the DC the even harmonics bring.
                for k in 0..2 {
                    let y = d[k] - self.dc_x[k] + dc_r * self.dc_y[k];
                    self.dc_x[k] = d[k];
                    self.dc_y[k] = y;
                    d[k] = w * y;
                }
                let (sl, sr_) = (wl + d[0], wr + d[1]);
                if auto_mk {
                    self.sh_in_ms += c * (0.5 * (wl * wl + wr * wr) - self.sh_in_ms);
                    self.sh_out_ms += c * (0.5 * (sl * sl + sr_ * sr_) - self.sh_out_ms);
                    if tick && self.sh_out_ms > 1e-15 && self.sh_in_ms > 1e-15 {
                        self.colour_mk_t = (self.sh_in_ms / self.sh_out_ms).sqrt().clamp(0.7, 4.0);
                    }
                } else {
                    self.colour_mk_t = 1.0;
                }
                self.colour_mk += glide * (self.colour_mk_t - self.colour_mk);
                wl = sl * self.colour_mk;
                wr = sr_ * self.colour_mk;
            } else {
                self.dc_x = [0.0; 2];
                self.dc_y = [0.0; 2];
                self.sh_in_ms = 0.0;
                self.sh_out_ms = 0.0;
                self.colour_mk = 1.0;
                self.colour_mk_t = 1.0;
            }

            let m = mix_s;
            let ol = (dl + m * (wl - dl)) * out_s;
            let or = (dr + m * (wr - dr)) * out_s;
            l[i] = ol;
            r[i] = or;

            self.col_in = self.col_in.max(xl.abs().max(xr.abs())).max(self.ext[0]);
            self.col_out = self.col_out.max(ol.abs().max(or.abs())).max(self.ext[1]);
            self.col_gr = self.col_gr.max(gra[0].max(gra[1])).max(self.ext[2]);
            self.col_n += 1;
            if self.col_n >= self.col_len {
                self.write_column(scope);
            }
        }
        self.reduction_db = block_gr.clamp(0.0, 100.0);
        self.level_db = block_lvl;
        if let Some(s) = scope {
            if s.len() >= scope::LEN {
                let flags = sc.is_some() as u32 | (keyed_sc as u32) << 1;
                s[scope::FLAGS].set(flags as f32);
                s[scope::LATENCY_MS].set(self.look as f32 * 1000.0 / sr);
                s[scope::LEVEL_NOW].set(block_lvl);
                s[scope::GR_NOW].set(self.reduction_db.max(self.ext[2]));
                s[scope::AUTO_MK].set(if auto_mk || static_mk.is_some() {
                    db_fast(self.auto_mk * self.colour_mk)
                } else {
                    0.0
                });
            }
        }
    }

    fn write_column(&mut self, scope: Option<&[AtomicF32]>) {
        if let Some(s) = scope {
            if s.len() >= scope::LEN {
                let p = self.hist_pos;
                s[scope::IN + p].set(db_fast(self.col_in).max(FLOOR_DB));
                s[scope::OUT + p].set(db_fast(self.col_out).max(FLOOR_DB));
                s[scope::GR + p].set(self.col_gr);
                self.hist_pos = (p + 1) % scope::HIST_LEN;
                s[scope::POS].set(self.hist_pos as f32);
            }
        }
        self.col_n = 0;
        self.col_in = 0.0;
        self.col_out = 0.0;
        self.col_gr = 0.0;
    }
}
