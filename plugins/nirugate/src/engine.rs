//! The sound of NIRUGATE, per sample:
//!
//! ```text
//! in ──┬─────────────── look-ahead delay ── gate ── transient ── ducker ──┬─ mix ── output ── clip guard
//!      │                                     ^                    ^       │
//!      └─ key (input or sidechain) ─ HP ─ LP ┘    key or self ─ HP ─ LP ──┘ (or the pump curve)
//! ```
//!
//! The detectors read the undelayed signal, so with look-ahead the gate is
//! open before a hit arrives. Every stage is a gain, so silence in gives
//! silence out. Nothing here allocates after `new`.
use crate::params::*;
use niruaudio::dsp::{db_to_gain, time_coef, Biquad, Shape};
use niruaudio::plugin::Transport;
use niruaudio::shared::AtomicF32;

/// Slots in `Shared::scope` for the display.
pub mod scope {
    /// The next history column (it scrolls from there).
    pub const POS: usize = 0;
    /// Bit 0: a sidechain is connected; bit 1: the gate is open; bit 2: the
    /// gate keys from the sidechain; bit 3: the ducker keys from it.
    pub const FLAGS: usize = 1;
    pub const BPM: usize = 2;
    pub const LATENCY_MS: usize = 3;
    /// The applied gain now (dB).
    pub const GAIN_NOW: usize = 4;
    pub const HIST_LEN: usize = 200;
    /// Input peak per column (dBFS).
    pub const IN: usize = 8;
    /// Key peak per column (dBFS, after the key filter).
    pub const KEY: usize = IN + HIST_LEN;
    /// Applied gain per column (dB).
    pub const GAIN: usize = KEY + HIST_LEN;
    pub const LEN: usize = GAIN + HIST_LEN;
}

/// One history column lasts this long (200 columns: 3.2 s).
const COLUMN_S: f32 = 0.016;
/// The detector's peak decay.
const ENV_MS: f32 = 8.0;
/// The detector holds each peak this long before it decays (0.6): longer
/// than the gap between the peaks of a 40 Hz note, so a low bass or guitar
/// note near the threshold no longer makes the gate chatter (or a keyed
/// ducker ripple) at twice its frequency.
const ENV_HOLD_MS: f32 = 12.5;

/// A peak follower that holds each peak for `hold` samples, then decays.
/// A new peak within 1.5 dB of the held one renews the hold (the sampled
/// peaks of a steady tone differ a little from cycle to cycle).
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
/// The lowest level shown and used in dB maths.
pub const FLOOR_DB: f32 = -100.0;

/// log2 with an error below 3e-5 (copied from NIRUVOC's chain.rs, as in NIRUTAPE).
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

/// 2^x with a small error, for gains (copied from NIRUVOC's chain.rs).
#[inline]
pub fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let i = x.floor();
    let f = x - i;
    let p = 1.0 + f * (0.695_976_1 + f * (0.224_554_5 + f * 0.079_440_24));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

#[inline]
fn db_fast(x: f32) -> f32 {
    6.020_6 * fast_log2(x)
}

#[inline]
fn gain_fast(db: f32) -> f32 {
    fast_exp2(db * (1.0 / 6.020_6))
}

/// Samples of look-ahead for choice `k`.
pub fn lookahead_samples(sr: f32, k: usize) -> usize {
    (sr * LOOKAHEAD_MS[k.min(LOOKAHEAD_MS.len() - 1)] * 0.001).round() as usize
}

/// A high-pass and a low-pass on a detector, each skipped when off.
#[derive(Clone, Copy, Default)]
struct KeyFilter {
    hp: Biquad,
    lp: Biquad,
    hp_on: bool,
    lp_on: bool,
}

impl KeyFilter {
    fn design(&mut self, sr: f32, hp: f32, lp: f32) {
        self.hp_on = hp > 20.5;
        self.lp_on = lp < 19_990.0;
        if self.hp_on {
            self.hp.design(Shape::HighPass, sr, hp, 0.707, 0.0);
        } else {
            self.hp.reset();
        }
        if self.lp_on {
            self.lp.design(Shape::LowPass, sr, lp, 0.707, 0.0);
        } else {
            self.lp.reset();
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let mut y = x;
        if self.hp_on {
            y = self.hp.tick(y);
        }
        if self.lp_on {
            y = self.lp.tick(y);
        }
        y
    }

    fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
    }
}

pub struct Engine {
    sr: f32,
    /// The look-ahead choice this engine runs with (fixed until a restart).
    look_choice: usize,
    look: usize,
    delay: [Vec<f32>; 2],
    dpos: usize,
    filt: (f32, f32),
    gate_key: KeyFilter,
    duck_key: KeyFilter,
    // Gate.
    pub gate_env: f32,
    gate_pk: u32,
    /// The detectors' peak hold (`ENV_HOLD_MS`; tests set 0 for the old one).
    pub env_hold_ms: f32,
    pub gate_open: bool,
    gate_hold: u32,
    pub gate_gain: f32,
    // Transient shaper envelopes: fast, slow attack, slow release.
    tr_a: f32,
    tr_b: f32,
    tr_c: f32,
    // Ducker.
    duck_env: f32,
    duck_pk: u32,
    pub duck_amt: f32,
    duck_hold: u32,
    /// The free-running pump position in quarter notes.
    pump_beats: f64,
    // Smoothed mix and output gain.
    mix_s: f32,
    out_s: f32,
    // Display history.
    col_len: usize,
    col_n: usize,
    col_in: f32,
    col_key: f32,
    col_lo: f32,
    col_hi: f32,
    hist_pos: usize,
    /// The deepest gain reduction (gate and ducker) of the last block, dB.
    pub reduction_db: f32,
}

impl Engine {
    pub fn new(sr: f32, look_choice: usize) -> Self {
        let look = lookahead_samples(sr, look_choice);
        let max = lookahead_samples(sr, LOOKAHEAD_MS.len() - 1);
        Engine {
            sr,
            look_choice,
            look,
            // Room for the longest look-ahead, so `set_look` never allocates.
            delay: [vec![0.0; max + 1], vec![0.0; max + 1]],
            dpos: 0,
            filt: (-1.0, -1.0),
            gate_key: KeyFilter::default(),
            duck_key: KeyFilter::default(),
            gate_env: 0.0,
            gate_pk: 0,
            env_hold_ms: ENV_HOLD_MS,
            gate_open: false,
            gate_hold: 0,
            gate_gain: 1.0,
            tr_a: 0.0,
            tr_b: 0.0,
            tr_c: 0.0,
            duck_env: 0.0,
            duck_pk: 0,
            duck_amt: 0.0,
            duck_hold: 0,
            pump_beats: 0.0,
            mix_s: -1.0,
            out_s: -1.0,
            col_len: ((sr * COLUMN_S) as usize).max(1),
            col_n: 0,
            col_in: 0.0,
            col_key: 0.0,
            col_lo: 1.0,
            col_hi: 1.0,
            hist_pos: 0,
            reduction_db: 0.0,
        }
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
        self.gate_key.reset();
        self.duck_key.reset();
        self.gate_env = 0.0;
        self.gate_pk = 0;
        self.gate_open = false;
        self.gate_hold = 0;
        self.gate_gain = 1.0;
        self.tr_a = 0.0;
        self.tr_b = 0.0;
        self.tr_c = 0.0;
        self.duck_env = 0.0;
        self.duck_pk = 0;
        self.duck_amt = 0.0;
        self.duck_hold = 0;
        self.pump_beats = 0.0;
        self.mix_s = -1.0;
        self.out_s = -1.0;
        self.col_n = 0;
        self.col_in = 0.0;
        self.col_key = 0.0;
        self.col_lo = 1.0;
        self.col_hi = 1.0;
        self.reduction_db = 0.0;
    }

    /// Process a block in place. `offset` is the block's position in the
    /// host block (`Context::block_offset`), for the pump's beat position.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        transport: &Transport,
        offset: usize,
        sidechain: Option<(&[f32], &[f32])>,
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let sr = self.sr;
        let n = l.len().min(r.len());
        let sc = sidechain.filter(|(a, b)| a.len() >= n && b.len() >= n);

        // Key filters (designed only when they change).
        let filt = (v[KEY_HPF], v[KEY_LPF]);
        if filt != self.filt {
            self.filt = filt;
            self.gate_key.design(sr, filt.0, filt.1);
            self.duck_key.design(sr, filt.0, filt.1);
        }
        let env_decay = 1.0 - time_coef(sr, ENV_MS);
        let env_hold = (self.env_hold_ms * 0.001 * sr) as u32;

        // Gate.
        let gate_on = v[GATE_ON] >= 0.5;
        let listen = v[KEY_LISTEN] >= 0.5;
        let mode = v[GATE_MODE] as usize;
        let thr = v[THRESHOLD];
        let thr_open = db_to_gain(thr);
        let thr_close = db_to_gain(thr - v[HYSTERESIS]);
        let range = v[RANGE];
        let floor = if range >= 79.9 {
            0.0
        } else {
            db_to_gain(-range)
        };
        let ratio_m1 = match mode {
            1 => 1.0,
            _ => 3.0,
        };
        let g_att = time_coef(sr, v[ATTACK]);
        let g_rel = time_coef(sr, v[RELEASE]);
        let g_hold = (v[HOLD] * 0.001 * sr) as u32;
        let gate_sc = v[KEY_SOURCE] >= 0.5 && sc.is_some();

        // Transient shaper: level independent (it works on level ratios).
        let shape_on = v[SHAPE_ON] >= 0.5;
        let speed = v[TR_SPEED] * 0.01;
        let t_fast = time_coef(sr, 0.2);
        let t_slow = time_coef(sr, 30.0 + (4.0 - 30.0) * speed);
        let rel_ms = 120.0 + (25.0 - 120.0) * speed;
        let t_rel = time_coef(sr, rel_ms);
        let t_rel_long = time_coef(sr, rel_ms * 4.0);
        let tr_att = v[TR_ATTACK];
        let tr_sus = v[TR_SUSTAIN];

        // Ducker.
        let duck_mode = v[DUCK_MODE] as usize;
        let depth = v[DUCK_DEPTH];
        let d_thr = v[DUCK_THRESHOLD];
        let d_att = time_coef(sr, v[DUCK_ATTACK]);
        let d_rel = time_coef(sr, v[DUCK_RELEASE]);
        let d_hold = (v[DUCK_HOLD] * 0.001 * sr) as u32;
        let duck_sc = duck_mode == DUCK_KEY && sc.is_some();
        let keyed_duck = duck_mode == DUCK_KEY || duck_mode == DUCK_SELF;
        // Pump: the curve in milliseconds within one period.
        let bpm = transport.bpm();
        let rate = RATE_BEATS[(v[PUMP_RATE] as usize).min(RATE_BEATS.len() - 1)];
        let period_ms = (rate * 60_000.0 / bpm) as f32;
        let p_att = v[DUCK_ATTACK].clamp(0.1, period_ms * 0.5);
        let p_hold = v[DUCK_HOLD].min((period_ms - p_att) * 0.5);
        let p_rel = v[DUCK_RELEASE].min(period_ms - p_att - p_hold).max(0.1);
        let p_curve = fast_exp2((v[PUMP_SHAPE] - 50.0) * 0.04);
        let declick = time_coef(sr, 0.3);
        let beats_per_sample = bpm / 60.0 / sr as f64;
        let synced = transport.playing && transport.beats.is_some();
        let host_beats = transport.beats.unwrap_or(0.0) + offset as f64 * beats_per_sample;

        // Mix and output (smoothed: no zipper noise).
        let mix = v[MIX] * 0.01;
        let out_g = db_to_gain(v[OUTPUT]);
        if self.mix_s < 0.0 {
            self.mix_s = mix;
            self.out_s = out_g;
        }
        let smooth = time_coef(sr, 15.0);
        let guard = v[CLIP_GUARD] >= 0.5;

        let cap = self.look + 1;
        let mut block_min = 1.0f32;
        for i in 0..n {
            let (xl, xr) = (l[i], r[i]);
            let in_m = 0.5 * (xl + xr);
            let sc_m = sc.map(|(a, b)| 0.5 * (a[i] + b[i])).unwrap_or(0.0);
            let need_gate_key = gate_on || listen;
            let gk = if need_gate_key {
                self.gate_key.tick(if gate_sc { sc_m } else { in_m })
            } else {
                0.0
            };

            // The look-ahead delay (it carries the key when listening).
            let (wl, wr) = if listen { (gk, gk) } else { (xl, xr) };
            let (dl, dr) = if self.look == 0 {
                (wl, wr)
            } else {
                self.delay[0][self.dpos] = wl;
                self.delay[1][self.dpos] = wr;
                let rp = (self.dpos + 1) % cap;
                self.dpos = rp;
                (self.delay[0][rp], self.delay[1][rp])
            };

            // Gate or expander.
            if gate_on {
                peak_hold(
                    &mut self.gate_env,
                    &mut self.gate_pk,
                    gk.abs(),
                    env_hold,
                    env_decay,
                );
                let target = if mode == MODE_GATE {
                    if self.gate_env > thr_open {
                        self.gate_open = true;
                        self.gate_hold = g_hold;
                    } else if self.gate_env < thr_close {
                        if self.gate_hold > 0 {
                            self.gate_hold -= 1;
                        } else {
                            self.gate_open = false;
                        }
                    }
                    if self.gate_open {
                        1.0
                    } else {
                        floor
                    }
                } else if self.gate_env > thr_open {
                    self.gate_open = true;
                    self.gate_hold = g_hold;
                    1.0
                } else if self.gate_hold > 0 {
                    self.gate_hold -= 1;
                    1.0
                } else {
                    self.gate_open = false;
                    let e_db = db_fast(self.gate_env).max(FLOOR_DB);
                    let t_db = (e_db - thr) * ratio_m1;
                    if t_db <= -range {
                        floor
                    } else {
                        gain_fast(t_db)
                    }
                };
                let k = if target > self.gate_gain {
                    g_att
                } else {
                    g_rel
                };
                self.gate_gain += k * (target - self.gate_gain);
            } else {
                self.gate_open = true;
                self.gate_gain = 1.0;
            }

            // Transient shaper on the delayed signal.
            let mut g_tr = 1.0;
            if shape_on {
                let d = dl.abs().max(dr.abs());
                // a: the level; b: a with a slow attack (it lags each onset);
                // c: a with a slow release (it hangs over each decay).
                let k = if d > self.tr_a { t_fast } else { t_rel };
                self.tr_a += k * (d - self.tr_a);
                if self.tr_a > self.tr_b {
                    self.tr_b += t_slow * (self.tr_a - self.tr_b);
                } else {
                    self.tr_b = self.tr_a;
                }
                if self.tr_a > self.tr_c {
                    self.tr_c = self.tr_a;
                } else {
                    self.tr_c += t_rel_long * (self.tr_a - self.tr_c);
                }
                const E: f32 = 1e-12;
                let la = fast_log2(self.tr_a + E);
                let lc = fast_log2(self.tr_c + E);
                let ta = ((la - fast_log2(self.tr_b + E)) * (6.020_6 / 9.0)).clamp(0.0, 1.0);
                let ts = ((lc - la) * (6.020_6 / 9.0)).clamp(0.0, 1.0);
                // Fade the sustain out near the noise floor (-70 .. -55 dBFS).
                let w = ((6.020_6 * lc + 70.0) * (1.0 / 15.0)).clamp(0.0, 1.0);
                g_tr = gain_fast(tr_att * ta + tr_sus * ts * w);
            }

            // Ducker.
            let mut g_duck = 1.0;
            if keyed_duck {
                let dk = self.duck_key.tick(if duck_sc { sc_m } else { in_m });
                peak_hold(
                    &mut self.duck_env,
                    &mut self.duck_pk,
                    dk.abs(),
                    env_hold,
                    env_decay,
                );
                let e_db = db_fast(self.duck_env).max(FLOOR_DB);
                let target = ((e_db - d_thr + 3.0) * (1.0 / 6.0)).clamp(0.0, 1.0);
                if target >= self.duck_amt {
                    self.duck_hold = d_hold;
                    self.duck_amt += d_att * (target - self.duck_amt);
                } else if self.duck_hold > 0 {
                    self.duck_hold -= 1;
                } else {
                    self.duck_amt += d_rel * (target - self.duck_amt);
                }
                g_duck = gain_fast(-depth * self.duck_amt);
            } else if duck_mode == DUCK_PUMP {
                let beats = if synced {
                    host_beats + i as f64 * beats_per_sample
                } else {
                    self.pump_beats
                };
                self.pump_beats = beats + beats_per_sample;
                let ph = (beats / rate).rem_euclid(1.0) as f32;
                let t = ph * period_ms;
                let amt = if t < p_att {
                    t / p_att
                } else if t < p_att + p_hold {
                    1.0
                } else {
                    let q = ((t - p_att - p_hold) / p_rel).min(1.0);
                    if q >= 1.0 {
                        0.0
                    } else {
                        fast_exp2(p_curve * fast_log2(1.0 - q))
                    }
                };
                self.duck_amt += declick * (amt - self.duck_amt);
                g_duck = gain_fast(-depth * self.duck_amt);
            } else if self.duck_amt > 1e-5 {
                // Ducker off: let go of the reduction smoothly (no jump).
                self.duck_amt -= declick * self.duck_amt;
                g_duck = gain_fast(-depth * self.duck_amt);
            } else {
                self.duck_amt = 0.0;
            }

            self.mix_s += smooth * (mix - self.mix_s);
            self.out_s += smooth * (out_g - self.out_s);
            let (mut ol, mut or) = if listen {
                (dl * self.out_s, dr * self.out_s)
            } else {
                let g = self.gate_gain * g_tr * g_duck;
                let gm = (1.0 + self.mix_s * (g - 1.0)) * self.out_s;
                (dl * gm, dr * gm)
            };
            if guard {
                ol = soft_ceiling(ol);
                or = soft_ceiling(or);
            }
            l[i] = ol;
            r[i] = or;

            let red = self.gate_gain * g_duck;
            block_min = block_min.min(red);
            let total = red * g_tr;
            self.col_in = self.col_in.max(xl.abs().max(xr.abs()));
            let key_now = if gate_on || !keyed_duck {
                gk.abs()
            } else {
                self.duck_env
            };
            self.col_key = self.col_key.max(key_now);
            self.col_lo = self.col_lo.min(total);
            self.col_hi = self.col_hi.max(total);
            self.col_n += 1;
            if self.col_n >= self.col_len {
                self.write_column(scope);
            }
        }
        self.reduction_db = (-db_fast(block_min)).clamp(0.0, 100.0);
        if let Some(s) = scope {
            if s.len() >= scope::LEN {
                let flags = sc.is_some() as u32
                    | (self.gate_open as u32) << 1
                    | (gate_sc as u32) << 2
                    | (duck_sc as u32) << 3;
                s[scope::FLAGS].set(flags as f32);
                s[scope::BPM].set(bpm as f32);
                s[scope::LATENCY_MS].set(self.look as f32 * 1000.0 / sr);
                s[scope::GAIN_NOW].set(-self.reduction_db);
            }
        }
    }

    fn write_column(&mut self, scope: Option<&[AtomicF32]>) {
        if let Some(s) = scope {
            if s.len() >= scope::LEN {
                let p = self.hist_pos;
                s[scope::IN + p].set(db_fast(self.col_in).max(FLOOR_DB));
                s[scope::KEY + p].set(db_fast(self.col_key).max(FLOOR_DB));
                let lo = db_fast(self.col_lo).max(FLOOR_DB);
                let hi = db_fast(self.col_hi).max(FLOOR_DB);
                s[scope::GAIN + p].set(if hi > -lo { hi } else { lo });
                self.hist_pos = (p + 1) % scope::HIST_LEN;
                s[scope::POS].set(self.hist_pos as f32);
            }
        }
        self.col_n = 0;
        self.col_in = 0.0;
        self.col_key = 0.0;
        self.col_lo = 1.0;
        self.col_hi = 1.0;
    }
}

/// Unity below -1 dBFS, then a tanh knee that never passes 0 dBFS.
#[inline]
pub fn soft_ceiling(x: f32) -> f32 {
    const T: f32 = 0.891;
    let a = x.abs();
    if a <= T {
        x
    } else {
        let y = T + (1.0 - T) * ((a - T) / (1.0 - T)).tanh();
        y.copysign(x)
    }
}
