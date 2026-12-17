//! The master chain (the FX page): the pads' sends feed the Tape Delay
//! (NIRUDELAY's echo) and the Abyss Reverb (NIRUVERB's, up to a minute,
//! freeze); a quarter of the delay goes on into the reverb. The pads and
//! the returns then pass Drive (NIRUTAPE's tape, a tube or rust), Sweep
//! (a slow or synced low-pass), Degrade (bits, rate, noise) and Glue (a
//! slow compressor, width and a limiter), the master level and a soft
//! ceiling that no sample passes. Each module fades in and out when it is
//! switched, so nothing clicks.
use crate::params::*;
use niruaudio::dsp::db_to_gain;
use niruaudio::engines::beat::inst::Svf;
use niruaudio::engines::echo::echo::Echo;
use niruaudio::engines::echo::params as dl;
use niruaudio::engines::tape::params as tpm;
use niruaudio::engines::tape::tape::Tape;
use niruaudio::engines::verb::params as rv;
use niruaudio::engines::verb::reverb::Reverb;

/// The most a slice may be (the engine's `CHUNK`).
pub const SLICE: usize = crate::engine::CHUNK;

/// The master's low cut (Hz).
pub const LOW_CUT_HZ: f32 = 28.0;

/// The ceiling no sample passes (-0.3 dBFS).
pub const CEILING: f32 = 0.966;

/// A module's on/off, faded over 30 ms.
#[derive(Clone, Copy)]
struct Fade {
    mix: f32,
}

impl Fade {
    /// Move towards `on`; (start, end) of this slice.
    fn step(&mut self, on: bool, k: f32) -> (f32, f32) {
        let a = self.mix;
        let t = if on { 1.0 } else { 0.0 };
        self.mix += (t - self.mix) * k;
        if (self.mix - t).abs() < 1e-4 {
            self.mix = t;
        }
        (a, self.mix)
    }
    fn live(&self, on: bool) -> bool {
        on || self.mix > 0.0
    }
}

pub struct Master {
    sr: f32,
    verb: Box<Reverb>,
    echo: Box<Echo>,
    tape: Box<Tape>,
    rv: Vec<f32>,
    dv: Vec<f32>,
    tv: Vec<f32>,
    al: [f32; SLICE],
    ar: [f32; SLICE],
    bl: [f32; SLICE],
    br: [f32; SLICE],
    ret_a: Fade,
    ret_b: Fade,
    drive: Fade,
    sweep: Fade,
    degrade: Fade,
    glue: Fade,
    // Drive's tone and its tube or rust state.
    drv_lp: [f32; 2],
    // Sweep: the filters and the free LFO's phase.
    swp: [Svf; 2],
    swp_ph: f64,
    swp_ctl: u32,
    // Degrade: held samples, the hold counter, the noise.
    deg_hold: [f32; 2],
    deg_n: f32,
    deg_rng: u32,
    deg_hiss: [f32; 2],
    deg_pop: f32,
    // Glue: detector and gain; the limiter.
    env: f32,
    glue_gr: f32,
    lim: f32,
    limit_gr: f32,
    master: f32,
    // Smoothed: drive amount, width, the push into the limiter.
    drv_amt: f32,
    width: f32,
    push: f32,
    // DC blocker.
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    dc_k: f32,
    low_cut: [Svf; 2],
    freeze: f32,
    quiet: usize,
}

impl Master {
    pub fn new(sr: f32) -> Self {
        Master {
            sr,
            verb: Box::new(Reverb::new(sr)),
            echo: Box::new(Echo::new(sr)),
            tape: Box::new(Tape::new(sr)),
            rv: rv::PARAMS.iter().map(|p| p.default).collect(),
            dv: dl::PARAMS.iter().map(|p| p.default).collect(),
            tv: tpm::PARAMS.iter().map(|p| p.default).collect(),
            al: [0.0; SLICE],
            ar: [0.0; SLICE],
            bl: [0.0; SLICE],
            br: [0.0; SLICE],
            ret_a: Fade { mix: 1.0 },
            ret_b: Fade { mix: 1.0 },
            drive: Fade { mix: 0.0 },
            sweep: Fade { mix: 0.0 },
            degrade: Fade { mix: 0.0 },
            glue: Fade { mix: 1.0 },
            drv_lp: [0.0; 2],
            swp: [Svf::default(); 2],
            swp_ph: 0.0,
            swp_ctl: 0,
            deg_hold: [0.0; 2],
            deg_n: 0.0,
            deg_rng: 0x2545_f491,
            deg_hiss: [0.0; 2],
            deg_pop: 0.0,
            env: 0.0,
            glue_gr: 0.0,
            lim: 1.0,
            limit_gr: 0.0,
            master: 1.0,
            drv_amt: 0.35,
            width: 1.0,
            push: db_to_gain(2.4),
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            dc_k: 1.0 - 2.0 * std::f32::consts::PI * 8.0 / sr,
            low_cut: {
                let mut f = Svf::default();
                f.set(sr, LOW_CUT_HZ, std::f32::consts::FRAC_1_SQRT_2);
                [f; 2]
            },
            freeze: 0.0,
            quiet: usize::MAX / 2,
        }
    }

    pub fn reset(&mut self) {
        self.verb.reset();
        self.echo.reset();
        self.tape.reset();
        self.env = 0.0;
        self.lim = 1.0;
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.drv_lp = [0.0; 2];
        for s in self.swp.iter_mut().chain(self.low_cut.iter_mut()) {
            s.clear();
        }
        self.swp_ph = 0.0;
        self.deg_hold = [0.0; 2];
        self.deg_n = 0.0;
        self.deg_hiss = [0.0; 2];
        self.deg_pop = 0.0;
        self.deg_rng = 0x2545_f491;
        self.quiet = usize::MAX / 2;
    }

    /// All sound off: the reverb and the delay stop at once.
    pub fn kill_tails(&mut self) {
        self.verb.silence();
        self.echo.reset();
        self.tape.reset();
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.drv_lp = [0.0; 2];
        for s in self.swp.iter_mut().chain(self.low_cut.iter_mut()) {
            s.clear();
        }
        self.deg_hold = [0.0; 2];
        self.deg_pop = 0.0;
        self.deg_hiss = [0.0; 2];
    }

    /// The returns have been silent for a while and nothing is frozen.
    pub fn idle(&self) -> bool {
        self.quiet > (self.sr * 0.5) as usize && self.freeze < 1e-3
    }

    pub fn glue_gr(&self) -> f32 {
        self.glue_gr
    }
    pub fn limit_gr(&self) -> f32 {
        self.limit_gr
    }

    /// The reverb's decay (ms) for the Size knob and the Size macro.
    pub fn reverb_decay_ms(v: &[f32]) -> f32 {
        let s = (v[REV_SIZE] * 0.01 + (v[MACRO_SIZE] - 50.0) * 0.008).clamp(0.0, 1.0);
        // 0.8 s to 60 s, most of the travel in the long half.
        800.0 * (75.0f32).powf(s * s * 0.6 + s * 0.4)
    }

    /// The longest the master rings after the pads stop (seconds).
    pub fn tail_s(v: &[f32]) -> f32 {
        let fb = (v[DLY_FEEDBACK] * 0.01).min(0.95);
        let echoes = if fb > 0.0 {
            (-60.0 / (20.0 * fb.log10())).min(40.0)
        } else {
            1.0
        };
        let dly = if v[DLY_ON] >= 0.5 { 2.0 * echoes } else { 0.0 };
        let rev = if v[REV_ON] >= 0.5 {
            Self::reverb_decay_ms(v) * 0.001 * 1.2
        } else {
            0.0
        };
        rev + dly.min(30.0)
    }

    fn set_reverb(&mut self, v: &[f32]) {
        let r = &mut self.rv;
        let s = (v[REV_SIZE] * 0.01 + (v[MACRO_SIZE] - 50.0) * 0.008).clamp(0.0, 1.0);
        r[rv::SPACE] = if s > 0.75 {
            6.0 // Abyss
        } else if s > 0.45 {
            4.0 // Cathedral
        } else if s > 0.2 {
            3.0 // Hall
        } else {
            1.0 // Chamber
        };
        r[rv::DECAY] = Self::reverb_decay_ms(v);
        r[rv::SIZE] = 40.0 + 60.0 * s;
        r[rv::PREDELAY] = 20.0 + 40.0 * s;
        let dark = (v[REV_DARK] * 0.01 + (v[MACRO_DARKNESS] - 50.0) * 0.006).clamp(0.0, 1.0);
        let tone = 1.0 - dark;
        r[rv::HIGH_DECAY] = 18.0 + 82.0 * tone;
        r[rv::HIGH_CUT] = 1800.0 * (7.0f32).powf(tone);
        r[rv::LOW_DECAY] = 120.0;
        r[rv::LOW_CUT] = 50.0;
        r[rv::EARLY] = 25.0;
        r[rv::MODULATION] = 55.0;
        r[rv::PITCH] = 0.0;
        r[rv::PITCH_AMOUNT] = 0.0;
        r[rv::FREEZE] = v[REV_FREEZE];
        r[rv::DUCKING] = 0.0;
        r[rv::DRIVE] = 0.0;
        r[rv::WIDTH] = 120.0;
        r[rv::MIX] = 100.0;
        r[rv::OUTPUT] = 0.0;
        r[rv::SWELL] = 0.0;
    }

    fn set_delay(&mut self, v: &[f32]) {
        let d = &mut self.dv;
        d[dl::MODE] = dl::MODE_TAPE as f32;
        d[dl::TIME] = 500.0;
        d[dl::SYNC] = echo_sync(v[DLY_TIME] as usize) as f32;
        d[dl::FEEDBACK] = v[DLY_FEEDBACK];
        d[dl::HEADS] = 0.0;
        d[dl::STEREO] = dl::ST_PINGPONG as f32;
        let wear = v[DLY_WEAR];
        d[dl::WOW] = wear * 0.8;
        d[dl::AGE] = wear;
        d[dl::DRIVE] = 20.0 + wear * 0.2;
        d[dl::LOW_CUT] = 120.0;
        d[dl::HIGH_CUT] = 4500.0 * (0.25f32).powf(wear * 0.01);
        d[dl::DIFFUSION] = 25.0;
        d[dl::DUCKING] = 0.0;
        d[dl::FREEZE] = 0.0;
        d[dl::MIX] = 100.0;
        d[dl::OUTPUT] = 0.0;
    }

    fn set_tape(&mut self, v: &[f32]) {
        let t = &mut self.tv;
        let a = v[DRV_AMOUNT];
        t[tpm::DRIVE] = a;
        t[tpm::HISS] = 0.0;
        t[tpm::MIX] = 100.0;
        t[tpm::OUTPUT] = 0.0;
        t[tpm::AUTO_GAIN] = 1.0;
        t[tpm::QUALITY] = 0.0;
        t[tpm::TAPE] = 0.0;
        t[tpm::COMP] = 15.0 + a * 0.35;
        t[tpm::SPEED] = 1.0;
        t[tpm::AGE] = 10.0;
        t[tpm::WOW] = 6.0;
        t[tpm::BIAS] = 12.0;
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.deg_rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.deg_rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// The pads' sum in `l`/`r` (at most `SLICE` samples) and the two
    /// sends; `bpm` the tempo, `beats` the song position at the slice's
    /// start when the host plays.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        bpm: f64,
        beats: Option<f64>,
        bar_beats: f64,
        l: &mut [f32],
        r: &mut [f32],
        a: (&[f32], &[f32]),
        b: (&[f32], &[f32]),
    ) {
        let n = l.len().min(SLICE);
        if n == 0 {
            return;
        }
        let k = 1.0 - (-(n as f32) / (0.03 * self.sr)).exp();
        let inv = 1.0 / n as f32;

        // ---------------------------------------------- returns
        let dly_on = v[DLY_ON] >= 0.5;
        let rev_on = v[REV_ON] >= 0.5;
        let (b0, b1) = self.ret_b.step(dly_on, k);
        let (a0, a1) = self.ret_a.step(rev_on, k);
        let mut loud = 0.0f32;
        if self.ret_b.live(dly_on) {
            self.set_delay(v);
            for i in 0..n {
                let g = b0 + (b1 - b0) * i as f32 * inv;
                self.bl[i] = b.0[i] * g;
                self.br[i] = b.1[i] * g;
            }
            self.echo
                .process(&self.dv, bpm, &mut self.bl[..n], &mut self.br[..n]);
        } else {
            self.bl[..n].fill(0.0);
            self.br[..n].fill(0.0);
        }
        if self.ret_a.live(rev_on) {
            self.set_reverb(v);
            for i in 0..n {
                let g = a0 + (a1 - a0) * i as f32 * inv;
                self.al[i] = (a.0[i] + 0.25 * self.bl[i]) * g;
                self.ar[i] = (a.1[i] + 0.25 * self.br[i]) * g;
            }
            self.verb
                .process(&self.rv, None, &mut self.al[..n], &mut self.ar[..n]);
        } else {
            self.al[..n].fill(0.0);
            self.ar[..n].fill(0.0);
        }
        for i in 0..n {
            loud = loud
                .max(self.al[i].abs())
                .max(self.bl[i].abs())
                .max(self.ar[i].abs());
            l[i] += self.al[i] + self.bl[i];
            r[i] += self.ar[i] + self.br[i];
        }
        if loud > 1e-5 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n);
        }
        let fz = if rev_on && v[REV_FREEZE] >= 0.5 {
            1.0
        } else {
            0.0
        };
        self.freeze += (fz - self.freeze) * k;

        // ---------------------------------------------- DC and rumble out
        // A DC blocker, then a gentle 12 dB/oct low cut at 28 Hz: what is
        // under it only eats headroom.
        for i in 0..n {
            for (c, s) in [(0usize, &mut l[i]), (1usize, &mut r[i])] {
                let y = *s - self.dc_x[c] + self.dc_k * self.dc_y[c];
                self.dc_x[c] = *s;
                self.dc_y[c] = if y.abs() < 1e-20 { 0.0 } else { y };
                *s = self.low_cut[c].tick(self.dc_y[c]).2;
            }
        }

        // ---------------------------------------------- drive
        let drv_on = v[DRV_ON] >= 0.5;
        if self.drive.live(drv_on) {
            let (m0, m1) = self.drive.step(drv_on, k);
            let mut tl = [0.0f32; SLICE];
            let mut tr = [0.0f32; SLICE];
            tl[..n].copy_from_slice(&l[..n]);
            tr[..n].copy_from_slice(&r[..n]);
            let amt0 = self.drv_amt;
            self.drv_amt += (v[DRV_AMOUNT] * 0.01 - self.drv_amt) * k;
            let amt1 = self.drv_amt;
            match v[DRV_TYPE] as usize {
                0 => {
                    self.set_tape(v);
                    self.tape.process(&self.tv, 1, &mut tl[..n], &mut tr[..n]);
                }
                kind => {
                    // Tube: a warm asymmetric curve; Rust: a harder one with
                    // a fold, kept dark.
                    let span = if kind == 1 { 6.0 } else { 14.0 };
                    let pw = if kind == 1 { 0.75 } else { 0.85 };
                    let (g0, g1) = (1.0 + amt0 * span, 1.0 + amt1 * span);
                    let (n0, n1) = (1.0 / g0.powf(pw), 1.0 / g1.powf(pw));
                    for (i, x) in tl[..n].iter_mut().chain(tr[..n].iter_mut()).enumerate() {
                        let f = (i % n) as f32 * inv;
                        let g = g0 + (g1 - g0) * f;
                        let norm = n0 + (n1 - n0) * f;
                        let u = *x * g;
                        *x = if kind == 1 {
                            let y = u + 0.15 * u * u.abs().min(1.0);
                            y / (1.0 + y.abs())
                        } else {
                            let f = (u * 0.5).sin() * 0.35 + u;
                            f / (1.0 + f.abs() * 0.9)
                        } * norm
                            * 1.4;
                    }
                }
            }
            // Tone: a one-pole low-pass, 1.5 to 16 kHz.
            let fc = 1500.0 * (10.7f32).powf(v[DRV_TONE] * 0.01);
            let c = 1.0 - (-std::f32::consts::TAU * fc / self.sr).exp();
            for i in 0..n {
                self.drv_lp[0] += (tl[i] - self.drv_lp[0]) * c;
                self.drv_lp[1] += (tr[i] - self.drv_lp[1]) * c;
                let m = m0 + (m1 - m0) * i as f32 * inv;
                l[i] += (self.drv_lp[0] - l[i]) * m;
                r[i] += (self.drv_lp[1] - r[i]) * m;
            }
        }

        // ---------------------------------------------- sweep
        let swp_on = v[SWP_ON] >= 0.5;
        if self.sweep.live(swp_on) {
            let (m0, m1) = self.sweep.step(swp_on, k);
            let rate = v[SWP_RATE] as usize;
            // The LFO's phase (0..1): free seconds, or bars of the song.
            let period_s = match rate {
                0 => 8.0,
                1 => 16.0,
                2 => 32.0,
                _ => 0.0,
            };
            let bars = [1.0, 2.0, 4.0, 8.0][rate.saturating_sub(3).min(3)];
            let ph = if period_s > 0.0 {
                self.swp_ph = (self.swp_ph + n as f64 / (period_s * self.sr as f64)).fract();
                self.swp_ph
            } else {
                let len = bars * bar_beats.max(1.0);
                match beats {
                    Some(bt) => (bt / len).rem_euclid(1.0),
                    None => {
                        let per = len * 60.0 / bpm.max(1.0);
                        self.swp_ph = (self.swp_ph + n as f64 / (per * self.sr as f64)).fract();
                        self.swp_ph
                    }
                }
            };
            let lfo = 0.5 - 0.5 * (std::f64::consts::TAU * ph).cos() as f32;
            let base = 120.0 * (100.0f32).powf(v[SWP_CUTOFF] * 0.01);
            let fc = (base * (2.0f32).powf(-6.0 * v[SWP_DEPTH] * 0.01 * (1.0 - lfo)))
                .clamp(40.0, self.sr * 0.45);
            for s in self.swp.iter_mut() {
                s.set(self.sr, fc, 0.9);
            }
            for i in 0..n {
                let m = m0 + (m1 - m0) * i as f32 * inv;
                let yl = self.swp[0].tick(l[i]).0;
                let yr = self.swp[1].tick(r[i]).0;
                l[i] += (yl - l[i]) * m;
                r[i] += (yr - r[i]) * m;
            }
            self.swp_ctl = self.swp_ctl.wrapping_add(1);
        }

        // ---------------------------------------------- degrade
        let deg_on = v[DEG_ON] >= 0.5;
        if self.degrade.live(deg_on) {
            let (m0, m1) = self.degrade.step(deg_on, k);
            let bits = 16.0 - 12.0 * v[DEG_BITS] * 0.01;
            let q = (2.0f32).powf(bits - 1.0);
            let hold = 1.0 + 23.0 * (v[DEG_RATE] * 0.01).powf(1.5);
            let noise = v[DEG_NOISE] * 0.01;
            let hiss_c = 1.0 - (-std::f32::consts::TAU * 3000.0 / self.sr).exp();
            for i in 0..n {
                self.deg_n -= 1.0;
                if self.deg_n <= 0.0 {
                    self.deg_n += hold;
                    self.deg_hold = [l[i], r[i]];
                }
                let mut y = [
                    (self.deg_hold[0] * q).round() / q,
                    (self.deg_hold[1] * q).round() / q,
                ];
                if noise > 0.0 {
                    let pop_chance = noise * 3.0 / self.sr;
                    if (self.rand() * 0.5 + 0.5) < pop_chance {
                        self.deg_pop = self.rand() * 0.6 * noise;
                    }
                    for c in 0..2 {
                        let w = self.rand();
                        self.deg_hiss[c] += (w - self.deg_hiss[c]) * hiss_c;
                        y[c] += self.deg_hiss[c] * 0.02 * noise + self.deg_pop;
                    }
                    self.deg_pop *= 0.94;
                }
                let m = m0 + (m1 - m0) * i as f32 * inv;
                l[i] += (y[0] - l[i]) * m;
                r[i] += (y[1] - r[i]) * m;
            }
        }

        // ---------------------------------------------- glue
        let glue_on = v[GLUE_ON] >= 0.5;
        let (g0, g1) = self.glue.step(glue_on, k);
        let glue = v[GLUE_COMP] * 0.01;
        let thr = -8.0 - 20.0 * glue;
        let att = 1.0 - (-1.0 / (0.03 * self.sr)).exp();
        let rel = 1.0 - (-1.0 / (0.4 * self.sr)).exp();
        let (w0, p0) = (self.width, self.push);
        self.width += (v[GLUE_WIDTH] * 0.01 - self.width) * k;
        self.push += (db_to_gain(12.0 * v[GLUE_LIMIT] * 0.01) - self.push) * k;
        let (w1, p1) = (self.width, self.push);
        let mut gr_max = 0.0f32;
        for i in 0..n {
            let m = g0 + (g1 - g0) * i as f32 * inv;
            if m <= 0.0 {
                continue;
            }
            let p = l[i].abs().max(r[i].abs());
            let db = if p > 1e-6 { 20.0 * p.log10() } else { -120.0 };
            let over = (db - thr).max(0.0);
            let c = if over > self.env { att } else { rel };
            self.env += (over - self.env) * c;
            let gr = if glue > 0.0 { self.env * 0.6 } else { 0.0 };
            let g = db_to_gain(-gr + gr * 0.5);
            gr_max = gr_max.max(gr * m);
            // Width (mid and side), then the push into the limiter.
            let f = i as f32 * inv;
            let width = w0 + (w1 - w0) * f;
            let push = p0 + (p1 - p0) * f;
            let (mid, side) = ((l[i] + r[i]) * 0.5, (l[i] - r[i]) * 0.5 * width);
            let (wl, wr) = ((mid + side) * g * push, (mid - side) * g * push);
            l[i] += (wl - l[i]) * m;
            r[i] += (wr - r[i]) * m;
        }
        self.glue_gr = gr_max;

        // ---------------------------------------------- level and ceiling
        let (lv0, lvt) = (self.master, db_to_gain(v[MASTER]));
        self.master += (lvt - self.master) * k;
        let ceil = CEILING;
        let lrel = 1.0 - (-1.0 / (0.15 * self.sr)).exp();
        let latt = 1.0 - (-1.0 / (0.0008 * self.sr)).exp();
        let mut lgr = 0.0f32;
        for i in 0..n {
            let g = lv0 + (self.master - lv0) * i as f32 * inv;
            let (x, y) = (l[i] * g, r[i] * g);
            let p = x.abs().max(y.abs());
            let want = if p * self.lim > ceil * 0.94 {
                (ceil * 0.94 / p).min(1.0)
            } else {
                1.0
            };
            let c = if want < self.lim { latt } else { lrel };
            self.lim += (want - self.lim) * c;
            lgr = lgr.max(-20.0 * self.lim.max(1e-6).log10());
            l[i] = soft_ceiling(x * self.lim, ceil);
            r[i] = soft_ceiling(y * self.lim, ceil);
        }
        self.limit_gr = lgr;
    }
}

/// Our delay times (`DELAY_TIMES`) as the echo's sync choices.
fn echo_sync(i: usize) -> usize {
    match i {
        0 => 8, // 1/8
        1 => 9, // 1/8 D
        2 => 5, // 1/4
        3 => 6, // 1/4 D
        4 => 2, // 1/2
        5 => 3, // 1/2 D
        _ => 1, // 1 bar
    }
}

/// A soft knee from 90 % of the ceiling, never past it.
#[inline]
pub fn soft_ceiling(x: f32, c: f32) -> f32 {
    let k = 0.9 * c;
    let a = x.abs();
    if a <= k {
        return x;
    }
    let room = c - k;
    let y = k + room * ((a - k) / room).tanh();
    y.min(c).copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_passes_the_ceiling_with_every_module_on() {
        let mut m = Master::new(48000.0);
        let mut v = defaults();
        for p in [DRV_ON, SWP_ON, DEG_ON, GLUE_ON, DLY_ON, REV_ON] {
            v[p] = 1.0;
        }
        v[GLUE_LIMIT] = 100.0;
        v[MASTER] = 6.0;
        let z = [0.0f32; SLICE];
        let mut peak = 0.0f32;
        for j in 0..2000 {
            let mut l = [0.0f32; SLICE];
            let mut r = [0.0f32; SLICE];
            for i in 0..SLICE {
                let t = (j * SLICE + i) as f32 / 48000.0;
                l[i] = 4.0 * (t * 110.0 * std::f32::consts::TAU).sin();
                r[i] = -l[i];
            }
            let (al, ar) = (l, r);
            m.process(&v, 60.0, None, 4.0, &mut l, &mut r, (&al, &ar), (&z, &z));
            for i in 0..SLICE {
                assert!(l[i].is_finite() && r[i].is_finite());
                peak = peak.max(l[i].abs()).max(r[i].abs());
            }
        }
        assert!(peak <= CEILING + 1e-6, "{peak}");
    }

    #[test]
    fn the_reverb_reaches_a_minute() {
        let mut v = defaults();
        v[REV_SIZE] = 100.0;
        v[MACRO_SIZE] = 100.0;
        assert!(Master::reverb_decay_ms(&v) >= 59_000.0);
        v[REV_SIZE] = 0.0;
        v[MACRO_SIZE] = 0.0;
        assert!(Master::reverb_decay_ms(&v) < 1000.0);
    }
}
