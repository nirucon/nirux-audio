//! The sound: drawn shapes for volume, cutoff and pan, the trance gate and
//! the stutter, on one clock (the song position, a free clock at the host
//! tempo, or a clock restarted by hits). No latency: every stage works on
//! the current sample. See NOTES.md.
#![allow(clippy::needless_range_loop)]
use crate::params::*;
use crate::pattern::{self, Shape, Steps, ACCENT, LANES, MAX_STEPS, OFF, SLOTS, TIE};
use niruaudio::dsp::db_to_gain;
use niruaudio::plugin::Transport;
use niruaudio::shared::{AtomicF32, Shared};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::atomic::Ordering;

/// Slots in `Shared::scope`.
pub mod scope {
    /// The editor's page (lane being edited).
    pub const PAGE: usize = 0;
    /// Phases 0..1 of volume, filter, pan, the gate pattern and the stutter bar.
    pub const PHASE: usize = 1;
    /// The current shape values of volume, filter and pan (0..1).
    pub const VALUE: usize = 6;
    pub const GATE: usize = 9;
    pub const STUTTER: usize = 10;
    pub const ENV: usize = 11;
    /// Counts restarts by hits (the display flashes).
    pub const TRIG: usize = 12;
    pub const BPM: usize = 13;
    /// 0 free clock, 1 song position, 2 restarted by hits.
    pub const CLOCK: usize = 14;
    /// Editor state: what is dragged (0 none, 1 node, 2 tension, 3 paint).
    pub const DRAG: usize = 15;
    pub const DRAG_INDEX: usize = 16;
    /// Editor state: snap divisions (0: the default).
    pub const SNAP: usize = 17;
    /// A sidechain arrived in the last block.
    pub const HAS_SC: usize = 18;
    /// Editor state: the last step painted.
    pub const DRAG_LAST: usize = 19;
    pub const LEN: usize = 20;
}

/// The lowest tempo the stutter buffer is sized for.
const MIN_BPM: f64 = 20.0;

#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: [f32; 2],
    ic2: [f32; 2],
}

pub struct Engine {
    sr: f32,
    data_gen: u64,
    shapes: [[Shape; SLOTS]; LANES],
    gates: [Steps; SLOTS],
    /// Level of every gate step (accent 1, plain steps lower) per slot.
    gate_level: [[f32; MAX_STEPS]; SLOTS],
    accent_db: f32,
    stut_running: bool,
    stut: [u32; SLOTS],
    /// Clocks in quarter notes.
    free_beats: f64,
    trig_beats: f64,
    trig_count: u32,
    // Hit detector.
    hit_env: f32,
    slow_env: f32,
    armed: bool,
    holdoff: u32,
    // Envelope follower.
    env: f32,
    // Smoothers (one-pole states).
    vol_s: f32,
    flt_s: f32,
    pan_s: f32,
    gate_g: f32,
    on: [f32; 4],
    depth: [f32; 4],
    env_amt: f32,
    lmin: f32,
    lmax: f32,
    reso: f32,
    w_type: [f32; 3],
    mix: f32,
    out: f32,
    svf: Svf,
    // Stutter.
    cap: [Vec<f32>; 2],
    cur_step: i64,
    stut_on: bool,
    stut_t: usize,
    stut_rep: usize,
    stut_fade: usize,
    rng: u32,
    declick: [f32; 2],
    declick_c: f32,
    last_stut: [f32; 2],
    // Display.
    pub phases: [f32; 5],
    pub values: [f32; 3],
}

#[inline]
fn coef(sr: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (ms.max(0.01) * 0.001 * sr)).exp()
}

impl Engine {
    pub fn new(sample_rate: f32) -> Engine {
        let sr = sample_rate.max(8000.0);
        // One slice of a quarter note at the slowest tempo, and the fade.
        let cap = (sr as f64 * 60.0 / MIN_BPM) as usize + (sr * 0.03) as usize;
        let mut e = Engine {
            sr,
            data_gen: u64::MAX,
            shapes: [[Shape::default(); SLOTS]; LANES],
            gates: [Steps::default(); SLOTS],
            gate_level: [[1.0; MAX_STEPS]; SLOTS],
            accent_db: 6.0,
            stut_running: false,
            stut: [0; SLOTS],
            free_beats: 0.0,
            trig_beats: 0.0,
            trig_count: 0,
            hit_env: 0.0,
            slow_env: 0.0,
            armed: true,
            holdoff: 0,
            env: 0.0,
            vol_s: 1.0,
            flt_s: 1.0,
            pan_s: 0.0,
            gate_g: 1.0,
            on: [-1.0; 4],
            depth: [0.0; 4],
            env_amt: 0.0,
            lmin: 0.0,
            lmax: 0.0,
            reso: 0.0,
            w_type: [1.0, 0.0, 0.0],
            mix: 1.0,
            out: 1.0,
            svf: Svf::default(),
            cap: [vec![0.0; cap], vec![0.0; cap]],
            cur_step: i64::MIN,
            stut_on: false,
            stut_t: 0,
            stut_rep: 0,
            stut_fade: 1,
            rng: 0x1234_5678,
            declick: [0.0; 2],
            declick_c: 0.0,
            last_stut: [0.0; 2],
            phases: [0.0; 5],
            values: [1.0, 1.0, 0.5],
        };
        for lane in 0..LANES {
            for slot in 0..SLOTS {
                e.shapes[lane][slot] = pattern::default_shape(lane, slot);
            }
        }
        for slot in 0..SLOTS {
            e.gates[slot] = pattern::default_gate(slot);
            e.stut[slot] = pattern::default_stutter(slot);
        }
        e.prepare_gate_levels(6.0);
        e
    }

    /// Back to the start (no allocation).
    pub fn reset(&mut self) {
        self.free_beats = 0.0;
        self.trig_beats = 0.0;
        self.hit_env = 0.0;
        self.slow_env = 0.0;
        self.armed = true;
        self.holdoff = 0;
        self.env = 0.0;
        self.svf = Svf::default();
        self.cur_step = i64::MIN;
        self.stut_on = false;
        self.stut_t = 0;
        self.rng = 0x1234_5678;
        self.declick = [0.0; 2];
        self.last_stut = [0.0; 2];
        // Smoothers start where the current settings are (set on the next
        // block with `snap`).
        self.data_gen = u64::MAX;
        self.on = [-1.0; 4];
    }

    /// Read the patterns again when the editor or a preset changed them.
    pub fn sync_data(&mut self, shared: &Shared) {
        let g = shared.data_gen.load(Ordering::Acquire);
        if g == self.data_gen {
            return;
        }
        self.data_gen = g;
        let get = |i: usize| shared.data_get(i);
        for lane in 0..LANES {
            for slot in 0..SLOTS {
                self.shapes[lane][slot] = pattern::read_shape(get, lane, slot);
            }
        }
        for slot in 0..SLOTS {
            self.gates[slot] = pattern::read_gate(get, slot);
            self.stut[slot] = pattern::read_stutter(get, slot);
        }
        self.prepare_gate_levels(self.accent_db);
    }

    /// The level of every gate step: accents at 1, plain steps `accent_db`
    /// lower when the pattern has accents, ties at the level they continue.
    fn prepare_gate_levels(&mut self, accent_db: f32) {
        self.accent_db = accent_db;
        let plain = db_to_gain(-accent_db);
        for slot in 0..SLOTS {
            let st = &self.gates[slot].0;
            let has = st.contains(&ACCENT);
            let mut last = 1.0;
            for i in 0..MAX_STEPS {
                let lv = match st[i] {
                    ACCENT => 1.0,
                    TIE => last,
                    _ => {
                        if has {
                            plain
                        } else {
                            1.0
                        }
                    }
                };
                if st[i] != TIE {
                    last = lv;
                }
                self.gate_level[slot][i] = lv;
            }
        }
    }

    #[inline]
    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn tail_samples(&self) -> u32 {
        if self.stut_running {
            // A repeating step at the slowest tempo.
            (self.sr as f64 * 60.0 / MIN_BPM) as u32
        } else {
            (self.sr * 0.2) as u32
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        tr: &Transport,
        offset: usize,
        sidechain: Option<(&[f32], &[f32])>,
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let sr = self.sr;
        let n = l.len();
        let bpm = tr.bpm();
        let bps = bpm / 60.0 / sr as f64;
        let synced = tr.playing && tr.beats.is_some();
        let host0 = tr.beats.unwrap_or(0.0) + offset as f64 * bps;

        // Settings.
        let trig_src = idx(v[TRIG_SOURCE], TRIG_SOURCES.len());
        let one_shot = trig_src != TRIG_SONG && v[TRIG_MODE] >= 0.5;
        let thr = db_to_gain(v[TRIG_THRESHOLD]);
        let hit_rel = coef(sr, 5.0);
        let slow_att = coef(sr, 30.0);
        let slow_rel = coef(sr, 200.0);
        let sc_ok = sidechain.is_some_and(|(a, _)| a.len() >= n);
        let env_sc = v[ENV_SOURCE] >= 0.5 && sc_ok;
        let trig_sc = trig_src == TRIG_SIDECHAIN && sc_ok;
        let env_target = idx(v[ENV_TARGET], ENV_TARGETS.len());
        let env_att = coef(sr, v[ENV_ATTACK]);
        let env_rel = coef(sr, v[ENV_RELEASE]);
        let smooth = coef(sr, v[SMOOTH]);
        let slow = coef(sr, 20.0);
        let on_c = coef(sr, 8.0);

        let rate = |p: usize| RATE_BEATS[idx(v[p], RATES.len())];
        let lens = [rate(VOL_RATE), rate(FLT_RATE), rate(PAN_RATE)];
        let slots = [
            idx(v[VOL_PATTERN], SLOTS),
            idx(v[FLT_PATTERN], SLOTS),
            idx(v[PAN_PATTERN], SLOTS),
        ];
        let gate_slot = idx(v[GATE_PATTERN], SLOTS);
        let gate_step = rate(GATE_RATE);
        let gate_n = GATE_STEP_N[idx(v[GATE_STEPS], GATE_STEP_N.len())];
        let gate_len = v[GATE_LENGTH] * 0.01;
        let g_att = coef(sr, v[GATE_ATTACK]);
        let g_rel = coef(sr, v[GATE_RELEASE]);
        if v[GATE_ACCENT] != self.accent_db {
            self.prepare_gate_levels(v[GATE_ACCENT]);
        }
        let stut_mode = idx(v[STUT_MODE], STUT_MODES.len());
        self.stut_running = stut_mode != STUT_OFF;
        let stut_bits = self.stut[idx(v[STUT_PATTERN], SLOTS)];
        let grid = GRID_BEATS[idx(v[STUT_GRID], GRIDS.len())];
        let grid_n = (4.0 / grid).round() as i64;
        // Samples per quarter note (the buffer holds one at the slowest tempo).
        let spb = (1.0 / bps.max(1e-12)).min(sr as f64 * 60.0 / MIN_BPM);
        let rep = ((REPEAT_BEATS[idx(v[STUT_REPEAT], REPEATS.len())] * spb) as usize)
            .clamp(16, self.cap[0].len() / 2);
        let fade = ((v[STUT_EDGE] * 0.001 * sr) as usize).clamp(1, rep / 2);
        let chance = v[STUT_CHANCE] * 0.01;
        self.declick_c = coef(sr, (v[STUT_EDGE] * 0.5).max(0.3));

        let ftype = idx(v[FLT_TYPE], FILTER_TYPES.len());
        let w_target = [
            (ftype == 0) as u8 as f32,
            (ftype == 1) as u8 as f32,
            (ftype == 2) as u8 as f32,
        ];
        let lmin_t = v[FLT_MIN].clamp(20.0, 20000.0).ln();
        let lmax_t = v[FLT_MAX].clamp(20.0, 20000.0).ln();
        let reso_t = v[FLT_RESO] * 0.01;
        let on_t = [
            (v[VOL_ON] >= 0.5) as u8 as f32,
            (v[FLT_ON] >= 0.5) as u8 as f32,
            (v[PAN_ON] >= 0.5) as u8 as f32,
            (v[GATE_ON] >= 0.5) as u8 as f32,
        ];
        let depth_t = [
            v[VOL_DEPTH] * 0.01,
            v[FLT_DEPTH] * 0.01,
            v[PAN_DEPTH] * 0.01,
            v[GATE_DEPTH] * 0.01,
        ];
        let env_amt_t = v[ENV_AMOUNT] * 0.01;
        let mix_t = v[MIX] * 0.01;
        let out_t = db_to_gain(v[OUTPUT]);
        if self.on[0] < 0.0 {
            // First block after a reset: start at the settings.
            self.on = on_t;
            self.depth = depth_t;
            self.env_amt = env_amt_t;
            self.lmin = lmin_t;
            self.lmax = lmax_t;
            self.reso = reso_t;
            self.w_type = w_target;
            self.mix = mix_t;
            self.out = out_t;
        }
        let max_f = (sr * 0.45).min(20000.0);
        let oct4 = 4.0 * std::f32::consts::LN_2;

        for i in 0..n {
            let (xl, xr) = (l[i], r[i]);
            // Clocks.
            let song = if synced {
                host0 + i as f64 * bps
            } else {
                self.free_beats
            };
            self.free_beats += bps;
            // Hits restart the clock.
            let key = if trig_sc {
                let (a, b) = sidechain.unwrap();
                (a[i] + b[i]) * 0.5
            } else {
                (xl + xr) * 0.5
            };
            // A hit: the fast peak level passes the threshold and jumps 6 dB
            // over the slow level (a steady sound never restarts the shapes).
            let k = key.abs();
            self.hit_env = if k > self.hit_env {
                k
            } else {
                self.hit_env - self.hit_env * hit_rel
            };
            self.slow_env += (k - self.slow_env)
                * if k > self.slow_env {
                    slow_att
                } else {
                    slow_rel
                };
            if self.holdoff > 0 {
                self.holdoff -= 1;
            }
            if trig_src != TRIG_SONG {
                if self.armed
                    && self.holdoff == 0
                    && self.hit_env >= thr
                    && self.hit_env > 2.0 * self.slow_env
                {
                    self.trig_beats = 0.0;
                    self.trig_count = self.trig_count.wrapping_add(1);
                    self.armed = false;
                    self.holdoff = (sr * 0.03) as u32;
                } else if !self.armed && self.hit_env < 1.4 * self.slow_env {
                    self.armed = true;
                }
            }
            let beats = if trig_src == TRIG_SONG {
                song
            } else {
                self.trig_beats
            };
            self.trig_beats += bps;

            // The envelope follower (0..1 over -60..0 dBFS).
            let e_in = if env_sc {
                let (a, b) = sidechain.unwrap();
                a[i].abs().max(b[i].abs())
            } else {
                xl.abs().max(xr.abs())
            };
            self.env += (e_in - self.env) * if e_in > self.env { env_att } else { env_rel };
            let env_n = if self.env > 1e-3 {
                ((20.0 * self.env.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // Settings glide.
            for j in 0..4 {
                self.on[j] += (on_t[j] - self.on[j]) * on_c;
                self.depth[j] += (depth_t[j] - self.depth[j]) * slow;
            }
            self.env_amt += (env_amt_t - self.env_amt) * slow;
            self.mix += (mix_t - self.mix) * slow;
            self.out += (out_t - self.out) * slow;
            let m = self.env_amt * env_n;
            let dmod = |lane: usize| -> f32 {
                if env_target == ENV_ALL || env_target == lane + 1 {
                    m
                } else {
                    0.0
                }
            };

            // Shape values.
            let mut y = [1.0f32; 3];
            for lane in 0..LANES {
                let len = lens[lane];
                let sh = &self.shapes[lane][slots[lane]];
                y[lane] = if one_shot && beats >= len {
                    sh.end_value()
                } else {
                    let ph = (beats / len).rem_euclid(1.0) as f32;
                    self.phases[lane] = ph;
                    sh.value(ph)
                };
            }
            self.values = y;

            // Stutter (first, so the shapes play on over the repeats).
            let (mut sl, mut sr_) = (xl, xr);
            let step = (beats / grid).floor() as i64;
            self.phases[4] = ((beats / 4.0).rem_euclid(1.0)) as f32;
            if step != self.cur_step {
                if self.stut_on {
                    // Leave the repeat without a step.
                    self.declick[0] += self.last_stut[0] - xl;
                    self.declick[1] += self.last_stut[1] - xr;
                }
                self.stut_on = false;
                let first = self.cur_step == i64::MIN;
                self.cur_step = step;
                let ended = one_shot && beats >= 4.0;
                if stut_mode != STUT_OFF && !first && !ended {
                    let pos = step.rem_euclid(grid_n) as u32;
                    let hit = match stut_mode {
                        STUT_PATTERN_MODE => stut_bits & (1 << pos) != 0,
                        _ => true,
                    };
                    let step_len = (grid * spb) as usize;
                    if hit && self.rand() < chance && rep + 8 < step_len {
                        self.stut_on = true;
                        self.stut_t = 0;
                        self.stut_rep = rep;
                        self.stut_fade = fade;
                    }
                } else if stut_mode != STUT_OFF && first {
                    // Keep the random sequence the same for every render.
                    self.rng = 0x1234_5678;
                }
            } else if self.stut_on && stut_mode == STUT_OFF {
                self.declick[0] += self.last_stut[0] - xl;
                self.declick[1] += self.last_stut[1] - xr;
                self.stut_on = false;
            }
            if self.stut_on {
                let t = self.stut_t;
                let rp = self.stut_rep;
                let f = self.stut_fade;
                if t < rp + f {
                    self.cap[0][t] = xl;
                    self.cap[1][t] = xr;
                }
                if t >= rp {
                    let pos = (t - rp) % rp;
                    if pos < f {
                        let w = 0.5 - 0.5 * (PI * pos as f32 / f as f32).cos();
                        sl = self.cap[0][rp + pos] * (1.0 - w) + self.cap[0][pos] * w;
                        sr_ = self.cap[1][rp + pos] * (1.0 - w) + self.cap[1][pos] * w;
                    } else {
                        sl = self.cap[0][pos];
                        sr_ = self.cap[1][pos];
                    }
                }
                self.stut_t += 1;
                self.last_stut = [sl, sr_];
            }
            if self.declick[0] != 0.0 || self.declick[1] != 0.0 {
                sl += self.declick[0];
                sr_ += self.declick[1];
                self.declick[0] -= self.declick[0] * self.declick_c;
                self.declick[1] -= self.declick[1] * self.declick_c;
                if self.declick[0].abs() < 1e-7 && self.declick[1].abs() < 1e-7 {
                    self.declick = [0.0; 2];
                }
            }

            // Filter.
            let (mut wl, mut wr) = (sl, sr_);
            if on_t[1] > 0.0 || self.on[1] > 1e-5 {
                self.lmin += (lmin_t - self.lmin) * slow;
                self.lmax += (lmax_t - self.lmax) * slow;
                self.reso += (reso_t - self.reso) * slow;
                for t in 0..3 {
                    self.w_type[t] += (w_target[t] - self.w_type[t]) * on_c;
                }
                let d = (self.depth[1] + dmod(1)).clamp(0.0, 1.0);
                let yt = 1.0 - d * (1.0 - y[1]);
                self.flt_s += (yt - self.flt_s) * smooth;
                let yy = self.flt_s;
                let lo = self.lmin + yy * (self.lmax - self.lmin);
                let hi = self.lmax + yy * (self.lmin - self.lmax);
                let mut lf = lo + self.w_type[2] * (hi - lo);
                if env_target == ENV_CUTOFF {
                    lf += m * oct4;
                }
                let fc = lf.exp().clamp(16.0, max_f);
                let g = (PI * fc / sr).tan();
                let kq = 2.0 - 1.92 * self.reso;
                let a1 = 1.0 / (1.0 + g * (g + kq));
                let a2 = g * a1;
                let a3 = g * a2;
                let on = self.on[1];
                let mut run = |x: f32, c: usize| -> f32 {
                    let s = &mut self.svf;
                    let v3 = x - s.ic2[c];
                    let v1 = a1 * s.ic1[c] + a2 * v3;
                    let v2 = s.ic2[c] + a2 * s.ic1[c] + a3 * v3;
                    s.ic1[c] = 2.0 * v1 - s.ic1[c];
                    s.ic2[c] = 2.0 * v2 - s.ic2[c];
                    let hp = x - kq * v1 - v2;
                    let y = self.w_type[0] * v2 + self.w_type[1] * kq * v1 + self.w_type[2] * hp;
                    x + on * (y - x)
                };
                wl = run(sl, 0);
                wr = run(sr_, 1);
                if self.svf.ic1[0].abs() < 1e-15 {
                    self.svf.ic1[0] = 0.0;
                }
                if self.svf.ic2[0].abs() < 1e-15 {
                    self.svf.ic2[0] = 0.0;
                }
                if self.svf.ic1[1].abs() < 1e-15 {
                    self.svf.ic1[1] = 0.0;
                }
                if self.svf.ic2[1].abs() < 1e-15 {
                    self.svf.ic2[1] = 0.0;
                }
            } else {
                self.svf = Svf::default();
                self.flt_s = 1.0;
            }

            // Volume.
            let dv = (self.depth[0] + dmod(0)).clamp(0.0, 1.0) * self.on[0];
            let gv = 1.0 - dv * (1.0 - y[0]);
            self.vol_s += (gv - self.vol_s) * smooth;

            // Gate.
            let mut gate = 1.0;
            if on_t[3] > 0.0 || self.on[3] > 1e-5 {
                let total = gate_step * gate_n as f64;
                let target = if one_shot && beats >= total {
                    1.0
                } else {
                    let pos = beats / gate_step;
                    let s = (pos.floor() as i64).rem_euclid(gate_n as i64) as usize;
                    let frac = pos.rem_euclid(1.0) as f32;
                    self.phases[3] = ((beats / total).rem_euclid(1.0)) as f32;
                    let st = &self.gates[gate_slot].0;
                    let next = st[(s + 1) % gate_n];
                    let open = match st[s] {
                        OFF => false,
                        TIE => {
                            // A tie continues the step before it if that one plays.
                            let mut j = s;
                            let mut found = false;
                            for _ in 0..gate_n {
                                j = (j + gate_n - 1) % gate_n;
                                if st[j] != TIE {
                                    found = st[j] != OFF;
                                    break;
                                }
                            }
                            found && (next == TIE || frac < gate_len)
                        }
                        _ => next == TIE || frac < gate_len,
                    };
                    if open {
                        self.gate_level[gate_slot][s]
                    } else {
                        0.0
                    }
                };
                self.gate_g +=
                    (target - self.gate_g) * if target > self.gate_g { g_att } else { g_rel };
                let d = (self.depth[3] + dmod(0)).clamp(0.0, 1.0) * self.on[3];
                gate = 1.0 - d * (1.0 - self.gate_g);
            } else {
                self.gate_g = 1.0;
            }

            // Pan (a balance: the centre is unity, one side fades out).
            let dp = (self.depth[2] + dmod(2)).clamp(0.0, 1.0) * self.on[2];
            let pt = (y[2] - 0.5) * 2.0 * dp;
            self.pan_s += (pt - self.pan_s) * smooth;
            let (gl, gr) = if self.pan_s.abs() > 1e-6 {
                let p = self.pan_s.clamp(-1.0, 1.0);
                (
                    (p.max(0.0) * FRAC_PI_2).cos(),
                    ((-p).max(0.0) * FRAC_PI_2).cos(),
                )
            } else {
                (1.0, 1.0)
            };

            let g = self.vol_s * gate;
            let (yl, yr) = (wl * g * gl, wr * g * gr);
            l[i] = (xl + self.mix * (yl - xl)) * self.out;
            r[i] = (xr + self.mix * (yr - xr)) * self.out;
        }

        if let Some(s) = scope {
            for k in 0..5 {
                s[scope::PHASE + k].set(self.phases[k]);
            }
            for k in 0..3 {
                s[scope::VALUE + k].set(self.values[k]);
            }
            s[scope::GATE].set(self.gate_g);
            s[scope::STUTTER].set(self.stut_on as u8 as f32);
            s[scope::ENV].set(self.env);
            s[scope::TRIG].set((self.trig_count % 1_000_000) as f32);
            s[scope::BPM].set(bpm as f32);
            s[scope::CLOCK].set(if trig_src != TRIG_SONG {
                2.0
            } else if synced {
                1.0
            } else {
                0.0
            });
            s[scope::HAS_SC].set(sc_ok as u8 as f32);
        }
    }
}
