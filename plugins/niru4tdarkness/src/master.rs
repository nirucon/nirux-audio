//! The master bus: send A feeds a huge reverb (NIRUVERB's, rooms to the
//! abyss, decay to a minute, freeze, a tail sinking an octave), send B a
//! tape delay (NIRUDELAY's, one to three heads, synced to the tempo, wow,
//! flutter and age; a little of it goes on into the reverb). The tracks
//! and the returns go through a tape machine (NIRUTAPE's, cassette or
//! reel, saturation, squash, an optional faint hiss), a glue compressor
//! and a soft limiter under the ceiling, with the DC taken out first, so
//! the output never clips and never turns into noise.
use crate::params::*;
use niruaudio::dsp::db_to_gain;
use niruaudio::engines::echo::echo::Echo;
use niruaudio::engines::echo::params as dl;
use niruaudio::engines::tape::params as tpm;
use niruaudio::engines::tape::tape::Tape;
use niruaudio::engines::verb::params as rv;
use niruaudio::engines::verb::reverb::Reverb;

/// The most a slice may be (the engine's `CHUNK`).
const SLICE: usize = crate::engine::CHUNK;

pub struct Master {
    sr: f32,
    verb: Box<Reverb>,
    echo: Box<Echo>,
    tape: Box<Tape>,
    rv: [f32; 19],
    dv: Vec<f32>,
    tv: Vec<f32>,
    al: [f32; SLICE],
    ar: [f32; SLICE],
    bl: [f32; SLICE],
    br: [f32; SLICE],
    /// Return gains (smoothed).
    ret_a: f32,
    ret_b: f32,
    master: f32,
    /// Tape machine on (0..1, faded in and out).
    tape_mix: f32,
    // Glue: the detector (dB above threshold, smoothed) and its gain.
    env: f32,
    glue_gr: f32,
    // Limiter.
    lim: f32,
    limit_gr: f32,
    // DC blocker state.
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    dc_k: f32,
    freeze: f32,
    /// Samples since the returns last carried sound.
    quiet: usize,
}

impl Master {
    pub fn new(sr: f32) -> Self {
        let mut rvv = [0.0f32; 19];
        for (i, p) in rv::PARAMS.iter().enumerate() {
            rvv[i] = p.default;
        }
        Master {
            sr,
            verb: Box::new(Reverb::new(sr)),
            echo: Box::new(Echo::new(sr)),
            tape: Box::new(Tape::new(sr)),
            rv: rvv,
            dv: dl::PARAMS.iter().map(|p| p.default).collect(),
            tv: tpm::PARAMS.iter().map(|p| p.default).collect(),
            al: [0.0; SLICE],
            ar: [0.0; SLICE],
            bl: [0.0; SLICE],
            br: [0.0; SLICE],
            ret_a: 0.0,
            ret_b: 0.0,
            master: 1.0,
            tape_mix: 0.0,
            env: 0.0,
            glue_gr: 0.0,
            lim: 1.0,
            limit_gr: 0.0,
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            dc_k: 1.0 - 2.0 * std::f32::consts::PI * 8.0 / sr,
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
        self.quiet = usize::MAX / 2;
    }

    /// All sound off: the reverb and the delay stop at once.
    pub fn kill_tails(&mut self) {
        self.verb.reset();
        self.echo.reset();
    }

    /// The returns have been silent for a while and nothing is frozen.
    pub fn idle(&self) -> bool {
        self.quiet > (self.sr * 0.5) as usize && self.freeze < 1e-3
    }

    /// The longest the master rings after the tracks stop (seconds).
    pub fn tail_s(v: &[f32]) -> f32 {
        let fb = (v[DLY_FEEDBACK] * 0.01).min(0.95);
        let echoes = if fb > 0.0 {
            (-60.0 / (20.0 * fb.log10())).min(40.0)
        } else {
            1.0
        };
        let dly = v[DLY_TIME] * 0.001 * echoes;
        v[REV_DECAY] * 0.001 * 1.2 + dly.min(30.0)
    }

    pub fn glue_gr(&self) -> f32 {
        self.glue_gr
    }
    pub fn limit_gr(&self) -> f32 {
        self.limit_gr
    }
    pub fn freeze_level(&self) -> f32 {
        self.freeze
    }

    fn set_reverb(&mut self, v: &[f32]) {
        let r = &mut self.rv;
        r[rv::SPACE] = v[REV_SPACE];
        r[rv::DECAY] = v[REV_DECAY];
        r[rv::SIZE] = v[REV_SIZE];
        r[rv::PREDELAY] = v[REV_PREDELAY];
        let tone = v[REV_TONE] * 0.01;
        // Dark (a short, low treble) to open.
        r[rv::HIGH_DECAY] = 18.0 + 82.0 * tone;
        r[rv::HIGH_CUT] = 2200.0 * (7.0f32).powf(tone);
        r[rv::LOW_DECAY] = 125.0;
        r[rv::LOW_CUT] = 45.0;
        r[rv::EARLY] = 30.0;
        r[rv::MODULATION] = 55.0;
        let sh = v[REV_SHIMMER];
        r[rv::PITCH] = if sh > 0.5 { 1.0 } else { 0.0 };
        r[rv::PITCH_AMOUNT] = sh;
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
        let heads = v[DLY_HEADS] as usize;
        d[dl::MODE] = if heads == 0 {
            dl::MODE_TAPE as f32
        } else {
            dl::MODE_MULTI as f32
        };
        d[dl::TIME] = v[DLY_TIME].clamp(dl::MIN_MS, dl::MAX_MS);
        d[dl::SYNC] = echo_sync(v[DLY_SYNC] as usize) as f32;
        d[dl::FEEDBACK] = v[DLY_FEEDBACK];
        d[dl::HEADS] = v[DLY_HEADS];
        d[dl::STEREO] = if v[DLY_PINGPONG] >= 0.5 {
            dl::ST_PINGPONG as f32
        } else {
            dl::ST_WIDE as f32
        };
        let wear = v[DLY_WOW];
        d[dl::WOW] = wear * 0.8;
        d[dl::AGE] = wear;
        d[dl::DRIVE] = 20.0 + wear * 0.2;
        let tone = v[DLY_TONE] * 0.01;
        d[dl::LOW_CUT] = 120.0;
        d[dl::HIGH_CUT] = 1800.0 * (6.0f32).powf(tone);
        d[dl::DIFFUSION] = 20.0;
        d[dl::DUCKING] = 0.0;
        d[dl::FREEZE] = 0.0;
        d[dl::MIX] = 100.0;
        d[dl::OUTPUT] = 0.0;
    }

    fn set_tape(&mut self, v: &[f32]) -> bool {
        let m = v[TAPE_MACHINE] as usize;
        let t = &mut self.tv;
        t[tpm::DRIVE] = v[TAPE_DRIVE];
        t[tpm::HISS] = v[TAPE_HISS] * 0.6;
        t[tpm::MIX] = 100.0;
        t[tpm::OUTPUT] = 0.0;
        t[tpm::AUTO_GAIN] = 1.0;
        t[tpm::QUALITY] = 0.0;
        t[tpm::TAPE] = 0.0;
        t[tpm::COMP] = 15.0 + v[TAPE_DRIVE] * 0.35;
        match m {
            1 => {
                // Cassette: slow, dull, a little unsteady.
                t[tpm::SPEED] = 0.0;
                t[tpm::AGE] = 35.0;
                t[tpm::WOW] = 18.0;
                t[tpm::BIAS] = 35.0;
            }
            2 => {
                t[tpm::SPEED] = 1.0;
                t[tpm::AGE] = 8.0;
                t[tpm::WOW] = 5.0;
                t[tpm::BIAS] = 10.0;
            }
            _ => {
                t[tpm::SPEED] = 2.0;
                t[tpm::AGE] = 0.0;
                t[tpm::WOW] = 2.0;
                t[tpm::BIAS] = 0.0;
            }
        }
        m != 0
    }

    /// The tracks' sum in `l`/`r` (at most `SLICE` samples), the two sends.
    pub fn process(
        &mut self,
        v: &[f32],
        bpm: f64,
        l: &mut [f32],
        r: &mut [f32],
        a: (&[f32], &[f32]),
        b: (&[f32], &[f32]),
    ) {
        let n = l.len().min(SLICE);
        let k = 1.0 - (-(n as f32) / (0.03 * self.sr)).exp();

        // Delay first (its output also feeds the reverb a little).
        self.set_delay(v);
        self.bl[..n].copy_from_slice(&b.0[..n]);
        self.br[..n].copy_from_slice(&b.1[..n]);
        self.echo
            .process(&self.dv, bpm, &mut self.bl[..n], &mut self.br[..n]);
        self.set_reverb(v);
        for i in 0..n {
            self.al[i] = a.0[i] + 0.25 * self.bl[i];
            self.ar[i] = a.1[i] + 0.25 * self.br[i];
        }
        self.verb
            .process(&self.rv, None, &mut self.al[..n], &mut self.ar[..n]);

        let ta = if v[REV_RETURN] <= -59.9 {
            0.0
        } else {
            db_to_gain(v[REV_RETURN])
        };
        let tb = if v[DLY_RETURN] <= -59.9 {
            0.0
        } else {
            db_to_gain(v[DLY_RETURN])
        };
        let (a0, b0) = (self.ret_a, self.ret_b);
        self.ret_a += (ta - self.ret_a) * k;
        self.ret_b += (tb - self.ret_b) * k;
        let inv = 1.0 / n as f32;
        let mut loud = 0.0f32;
        for i in 0..n {
            let f = i as f32 * inv;
            let ga = a0 + (self.ret_a - a0) * f;
            let gb = b0 + (self.ret_b - b0) * f;
            let (wa, wb) = (self.al[i], self.bl[i]);
            loud = loud.max(wa.abs()).max(wb.abs()).max(self.ar[i].abs());
            l[i] += wa * ga + wb * gb;
            r[i] += self.ar[i] * ga + self.br[i] * gb;
        }
        if loud > 1e-5 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(n);
        }
        let fz = if v[REV_FREEZE] >= 0.5 { 1.0 } else { 0.0 };
        self.freeze += (fz - self.freeze) * k;

        // DC out.
        for i in 0..n {
            for (c, s) in [(0usize, &mut l[i]), (1usize, &mut r[i])] {
                let y = *s - self.dc_x[c] + self.dc_k * self.dc_y[c];
                self.dc_x[c] = *s;
                self.dc_y[c] = if y.abs() < 1e-20 { 0.0 } else { y };
                *s = self.dc_y[c];
            }
        }

        // The tape machine, faded in and out when switched.
        let on = self.set_tape(v);
        let target = if on { 1.0 } else { 0.0 };
        if on || self.tape_mix > 1e-4 {
            let m0 = self.tape_mix;
            self.tape_mix += (target - self.tape_mix) * k;
            if !on && self.tape_mix < 1e-3 {
                self.tape_mix = 0.0;
            }
            let mut tl = [0.0f32; SLICE];
            let mut tr = [0.0f32; SLICE];
            tl[..n].copy_from_slice(&l[..n]);
            tr[..n].copy_from_slice(&r[..n]);
            self.tape.process(&self.tv, 1, &mut tl[..n], &mut tr[..n]);
            for i in 0..n {
                let m = m0 + (self.tape_mix - m0) * i as f32 * inv;
                l[i] += (tl[i] - l[i]) * m;
                r[i] += (tr[i] - r[i]) * m;
            }
        }

        // Glue: a slow 2:1 bus compressor; its threshold falls with the
        // amount, half the reduction made up.
        let glue = v[GLUE] * 0.01;
        let thr = -6.0 - 18.0 * glue;
        let att = 1.0 - (-1.0 / (0.03 * self.sr)).exp();
        let rel = 1.0 - (-1.0 / (0.35 * self.sr)).exp();
        // A level clearly under the threshold needs no logarithm (it is
        // not over it); no reduction needs no gain (1 exactly).
        let below = db_to_gain(thr - 0.01);
        let mut gr_max = 0.0f32;
        for i in 0..n {
            let p = l[i].abs().max(r[i].abs());
            let over = if p <= below {
                0.0
            } else {
                let db = if p > 1e-6 { 20.0 * p.log10() } else { -120.0 };
                (db - thr).max(0.0)
            };
            let c = if over > self.env { att } else { rel };
            self.env += (over - self.env) * c;
            let gr = if glue > 0.0 { self.env * 0.5 } else { 0.0 };
            if gr != 0.0 {
                let g = db_to_gain(-gr + gr * 0.5);
                gr_max = gr_max.max(gr);
                l[i] *= g;
                r[i] *= g;
            }
        }
        self.glue_gr = gr_max;

        // Master level, then the limiter under the ceiling: a fast peak
        // follower and a soft knee that never lets a sample past it.
        let (m0, mt) = (self.master, db_to_gain(v[MASTER]));
        self.master += (mt - self.master) * k;
        let ceil = db_to_gain(v[CEILING]);
        let lrel = 1.0 - (-1.0 / (0.15 * self.sr)).exp();
        let latt = 1.0 - (-1.0 / (0.0008 * self.sr)).exp();
        // The meter's reduction: the lowest gain of the slice.
        let mut lmin = 1.0f32;
        for i in 0..n {
            let g = m0 + (self.master - m0) * i as f32 * inv;
            let (x, y) = (l[i] * g, r[i] * g);
            let p = x.abs().max(y.abs());
            let want = if p * self.lim > ceil * 0.94 {
                (ceil * 0.94 / p).min(1.0)
            } else {
                1.0
            };
            let c = if want < self.lim { latt } else { lrel };
            self.lim += (want - self.lim) * c;
            lmin = lmin.min(self.lim);
            l[i] = soft_ceiling(x * self.lim, ceil);
            r[i] = soft_ceiling(y * self.lim, ceil);
        }
        self.limit_gr = 0.0f32.max(-20.0 * lmin.max(1e-6).log10());
    }
}

/// Our sync choices (`DELAY_SYNCS`) as the echo's (`dl::SYNCS`).
fn echo_sync(i: usize) -> usize {
    match i {
        1 => 8, // 1/8
        2 => 9, // 1/8 D
        3 => 5, // 1/4
        4 => 6, // 1/4 D
        5 => 2, // 1/2
        6 => 3, // 1/2 D
        7 => 1, // 1 bar
        _ => 0,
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
    fn nothing_passes_the_ceiling() {
        let mut m = Master::new(48000.0);
        let mut v = defaults();
        v[CEILING] = -1.0;
        v[GLUE] = 0.0;
        let c = db_to_gain(-1.0);
        let z = [0.0f32; SLICE];
        let mut peak = 0.0f32;
        for j in 0..2000 {
            let mut l = [0.0f32; SLICE];
            let mut r = [0.0f32; SLICE];
            for i in 0..SLICE {
                let t = (j * SLICE + i) as f32 / 48000.0;
                l[i] = 4.0 * (t * 220.0 * std::f32::consts::TAU).sin();
                r[i] = -l[i];
            }
            m.process(&v, 90.0, &mut l, &mut r, (&z, &z), (&z, &z));
            for i in 0..SLICE {
                assert!(l[i].is_finite() && r[i].is_finite());
                peak = peak.max(l[i].abs()).max(r[i].abs());
            }
        }
        assert!(peak <= c + 1e-6, "{peak} over {c}");
    }

    #[test]
    fn the_soft_ceiling_is_a_wire_below_its_knee() {
        assert_eq!(soft_ceiling(0.5, 1.0), 0.5);
        assert!(soft_ceiling(10.0, 1.0) <= 1.0);
        assert!(soft_ceiling(-10.0, 0.5) >= -0.5);
    }
}
