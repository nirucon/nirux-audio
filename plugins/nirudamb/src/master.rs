//! The master bus: the two send returns (NIRUDELAY's echo on send A,
//! NIRUDRONE's dark reverb network on send B, with the echoes washing into
//! the reverb), then distortion, modulation (NIRUFX's chorus or drift), the
//! tempo-synced sweep filter and tremolo, tape (NIRUDRONE's tape stage,
//! wow, flutter and hiss), Darkness, width, the master fader and a safety
//! limiter. No latency: every stage works sample by sample (the wow reads a
//! few milliseconds back and swings around that, like NIRULOFI's).
// The bus walks small parallel arrays by index.
#![allow(clippy::needless_range_loop)]
use crate::params::*;
use niruaudio::dsp::oversample::Oversampler;
use niruaudio::dsp::{db_to_gain, Biquad, Shape};
use niruaudio::engines::drone::dsp::{svf_coefs, Rng, Svf, Walk};
use niruaudio::engines::drone::fx::{FxParams, Reverb, Tape};
use niruaudio::engines::echo::echo::Echo;
use niruaudio::engines::echo::params as dl;
use niruaudio::engines::modfx::fx::Fx;
use niruaudio::engines::modfx::params as mf;
use niruaudio::plugin::Transport;

/// The longest slice the bus takes at once (the reverb's limit).
pub const SLICE: usize = 256;
/// Samples of FX return `fx_tap` holds (a `process` call is one chunk).
const FX_TAP: usize = 4096;
/// Wow and flutter read around this many milliseconds back.
const WOW_MS: f32 = 3.0;
const WOW_LEN: usize = 4096;

#[derive(Clone, Copy)]
struct Sm(f32);
impl Sm {
    #[inline]
    fn to(&mut self, t: f32, k: f32) -> f32 {
        self.0 += (t - self.0) * k;
        self.0
    }
}

pub struct Master {
    sr: f32,
    echo: Box<Echo>,
    echo_v: Vec<f32>,
    reverb: Box<Reverb>,
    modfx: Box<Fx>,
    mod_v: Vec<f32>,
    dist_os: [Oversampler; 2],
    tape: Tape,
    sweep: [Svf; 2],
    dark_lp: [Svf; 2],
    shelf: [Biquad; 2],
    shelf_db: f32,
    wow_buf: [Box<[f32]>; 2],
    wow_w: usize,
    wow_walk: Walk,
    wow_rng: Rng,
    flutter_ph: f32,
    hiss_rng: Rng,
    hiss_lp: [f32; 2],
    /// Seconds of the instrument's sound left for the hiss to follow.
    pub hiss_env: f32,
    gains: [Sm; 12],
    lim_env: f32,
    pub reduction_db: f32,
    pub meter: [f32; 2],
    pub peak: [f32; 2],
    a: [[f32; SLICE]; 2],
    pub x: Box<crate::masterfx::MasterFx>,
    /// 0.21: the app records stems: `fx_tap` gets the FX return (the
    /// delay and reverb returns with Shimmer Down and a reverb Freeze) of
    /// the last `process`.
    pub stem_on: bool,
    pub fx_tap: [Vec<f32>; 2],
    fx_dry: Box<[[f32; SLICE]; 2]>,
    fx_at: usize,
}

impl Master {
    pub fn new(sr: f32) -> Self {
        let mut echo_v: Vec<f32> = dl::PARAMS.iter().map(|p| p.default).collect();
        echo_v[dl::MIX] = 100.0;
        echo_v[dl::AGE] = 10.0;
        echo_v[dl::DRIVE] = 20.0;
        echo_v[dl::STEREO] = dl::ST_WIDE as f32;
        let mut mod_v: Vec<f32> = mf::PARAMS.iter().map(|p| p.default).collect();
        mod_v[mf::MODE] = mf::DRIFT as f32;
        let mut dist_os = [Oversampler::new(), Oversampler::new()];
        for o in dist_os.iter_mut() {
            o.set_factor(2);
        }
        let mut rng = Rng::new(0x3a57);
        Master {
            sr,
            echo: Box::new(Echo::new(sr)),
            echo_v,
            reverb: Box::new(Reverb::new(sr)),
            modfx: Box::new(Fx::new(sr)),
            mod_v,
            dist_os,
            tape: Tape::new(sr),
            sweep: [Svf::default(); 2],
            dark_lp: [Svf::default(); 2],
            shelf: [Biquad::default(), Biquad::default()],
            shelf_db: f32::NAN,
            wow_buf: [
                vec![0.0; WOW_LEN].into_boxed_slice(),
                vec![0.0; WOW_LEN].into_boxed_slice(),
            ],
            wow_w: 0,
            wow_walk: Walk::new(&mut rng),
            wow_rng: rng,
            flutter_ph: 0.0,
            hiss_rng: Rng::new(0x41),
            hiss_lp: [0.0; 2],
            hiss_env: 0.0,
            gains: [Sm(0.0); 12],
            lim_env: 1.0,
            reduction_db: 0.0,
            meter: [0.0; 2],
            peak: [0.0; 2],
            a: [[0.0; SLICE]; 2],
            stem_on: false,
            fx_tap: [vec![0.0; FX_TAP], vec![0.0; FX_TAP]],
            fx_dry: Box::new([[0.0; SLICE]; 2]),
            fx_at: 0,
            x: Box::new(crate::masterfx::MasterFx::new(sr)),
        }
    }

    pub fn reset(&mut self) {
        self.echo.reset();
        self.reverb.restart();
        self.modfx.reset();
        for o in self.dist_os.iter_mut() {
            o.reset();
        }
        self.tape.restart();
        for s in self.sweep.iter_mut().chain(self.dark_lp.iter_mut()) {
            s.reset();
        }
        for b in self.shelf.iter_mut() {
            b.reset();
        }
        for b in self.wow_buf.iter_mut() {
            b.fill(0.0);
        }
        self.wow_rng = Rng::new(0x3a57);
        self.wow_walk = Walk::new(&mut self.wow_rng);
        self.flutter_ph = 0.0;
        self.hiss_rng = Rng::new(0x41);
        self.hiss_lp = [0.0; 2];
        self.hiss_env = 0.0;
        self.gains = [Sm(0.0); 12];
        self.lim_env = 1.0;
        self.meter = [0.0; 2];
        self.x.reset();
    }

    /// The longest tail of the bus (seconds) for these values.
    pub fn tail_s(v: &[f32]) -> f32 {
        let rv = v[REVERB_DECAY] * 0.001 * 1.3;
        let fb = (v[DELAY_FB] * 0.01).min(0.95);
        let dl = 2.0 / (1.0 - fb).max(0.05);
        rv.max(dl).max(crate::masterfx::MasterFx::tail_s(v)) + 0.5
    }

    /// Process a block in place. `main` is the channels' mix, `sa` and
    /// `sb` the sends (both are used as scratch). `beats` is the song
    /// position in quarter notes at the block's start.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        v: &[f32],
        t: &Transport,
        beats: f64,
        bpm: f64,
        sounding: bool,
        main: (&mut [f32], &mut [f32]),
        sa: (&mut [f32], &mut [f32]),
        sb: (&mut [f32], &mut [f32]),
    ) {
        let n = main.0.len();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(SLICE);
            let beat0 = beats + start as f64 * bpm / 60.0 / self.sr as f64;
            self.fx_at = start;
            self.slice(
                v,
                t,
                beat0,
                bpm,
                sounding,
                &mut main.0[start..start + len],
                &mut main.1[start..start + len],
                &mut sa.0[start..start + len],
                &mut sa.1[start..start + len],
                &mut sb.0[start..start + len],
                &mut sb.1[start..start + len],
            );
            start += len;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn slice(
        &mut self,
        v: &[f32],
        t: &Transport,
        beats: f64,
        bpm: f64,
        sounding: bool,
        ml: &mut [f32],
        mr: &mut [f32],
        al: &mut [f32],
        ar: &mut [f32],
        bl: &mut [f32],
        br: &mut [f32],
    ) {
        let n = ml.len();
        let sr = self.sr;
        let p = |i: usize| (v[i] * 0.01).clamp(0.0, 1.5);
        let dark = p(DARKNESS).min(1.0);
        let k = 1.0 - (-(n as f32) / (0.03 * sr)).exp();
        // Distance: the dry mix goes far away, the reverb hears it later.
        self.x.distance(v, k, ml, mr, bl, br);
        // Send A: the echo, then a little of it into the reverb.
        let beats_d = SYNC_BEATS[(v[DELAY_TIME] as usize).min(SYNC_BEATS.len() - 1)];
        let e = &mut self.echo_v;
        e[dl::MODE] = match v[DELAY_MODE] as usize {
            1 => dl::MODE_DIGITAL as f32,
            _ => dl::MODE_TAPE as f32,
        };
        e[dl::STEREO] = if v[DELAY_MODE] as usize == 2 {
            dl::ST_PINGPONG as f32
        } else {
            dl::ST_WIDE as f32
        };
        match dl::SYNC_BEATS
            .iter()
            .position(|b| (b - beats_d).abs() < 1e-6)
        {
            Some(i) if i > 0 => e[dl::SYNC] = i as f32,
            _ => {
                e[dl::SYNC] = 0.0;
                e[dl::TIME] =
                    ((beats_d * 60000.0 / bpm.max(1.0)) as f32).clamp(dl::MIN_MS, dl::MAX_MS);
            }
        }
        e[dl::FEEDBACK] = 95.0 * p(DELAY_FB).min(1.0);
        let tone = p(DELAY_TONE).min(1.0) * (1.0 - 0.5 * dark);
        e[dl::HIGH_CUT] = 1200.0 * (tone * 4.0).exp2();
        e[dl::LOW_CUT] = 80.0;
        e[dl::DIFFUSION] = 30.0;
        let ret_d = self.gains[0].to(p(DELAY_RETURN).min(1.0), k);
        let ret_r = self.gains[1].to(p(REVERB_RETURN).min(1.0) * (1.0 + 0.3 * dark), k);
        if ret_d > 1e-4 || p(DELAY_RETURN) > 0.0 {
            self.echo.process(&self.echo_v, bpm, al, ar);
        } else {
            al.fill(0.0);
            ar.fill(0.0);
        }
        for i in 0..n {
            bl[i] += al[i] * 0.35;
            br[i] += ar[i] * 0.35;
        }
        // Send B: the reverb (wet only into a cleared buffer).
        let fx = FxParams {
            rv_size: p(REVERB_SIZE).min(1.0),
            rv_decay_s: (v[REVERB_DECAY] * 0.001 * (1.0 + 0.4 * dark)).clamp(0.5, 40.0),
            rv_tone: (p(REVERB_TONE).min(1.0) * (1.0 - 0.6 * dark)).max(0.0),
            rv_mix: 1.0,
            ..FxParams::default()
        };
        self.x.shimmer_in(v, k, bl, br);
        if self.stem_on {
            // The FX return (stems): what the returns add from here on.
            self.fx_dry[0][..n].copy_from_slice(ml);
            self.fx_dry[1][..n].copy_from_slice(mr);
        }
        let [ra, rb] = &mut self.a;
        ra[..n].fill(0.0);
        rb[..n].fill(0.0);
        self.reverb
            .process(&fx, (&bl[..n], &br[..n]), &mut ra[..n], &mut rb[..n]);
        for i in 0..n {
            ra[i] *= ret_r * 1.6;
            rb[i] *= ret_r * 1.6;
            ml[i] += al[i] * ret_d + ra[i];
            mr[i] += ar[i] * ret_d + rb[i];
        }
        self.x.shimmer_out(&ra[..n], &rb[..n], ml, mr);
        // A non-finite reverb or shimmer state would silence the bus for
        // good (the output guard turns it into zeros): start them afresh.
        if self.x.blown || !(ra[n - 1].is_finite() && rb[n - 1].is_finite()) {
            self.x.blown = false;
            self.x.shim_reset();
            self.reverb.restart();
            for i in 0..n {
                if !(ml[i].is_finite() && mr[i].is_finite()) {
                    ml[i] = 0.0;
                    mr[i] = 0.0;
                }
            }
        }
        self.x.freeze(v, 1, &ra[..n], &rb[..n], ml, mr);
        if self.stem_on && self.fx_at + n <= FX_TAP {
            let at = self.fx_at;
            for i in 0..n {
                self.fx_tap[0][at + i] = ml[i] - self.fx_dry[0][i];
                self.fx_tap[1][at + i] = mr[i] - self.fx_dry[1][i];
            }
        }
        // Distortion.
        let dist = self.gains[2].to(p(DIST).min(1.0), k);
        if dist > 1e-4 {
            let pre = 1.0 + 24.0 * dist * dist;
            let post = 1.0 / (1.0 + 3.0 * dist);
            let f = |x: f32| {
                let y = x + 0.2 * x * x;
                y / (1.0 + y.abs())
            };
            for i in 0..n {
                let a = self.dist_os[0].process(ml[i] * pre, f) * post * 1.5;
                let b = self.dist_os[1].process(mr[i] * pre, f) * post * 1.5;
                ml[i] += (a - ml[i]) * dist.min(1.0).sqrt();
                mr[i] += (b - mr[i]) * dist.min(1.0).sqrt();
            }
        }
        // Modulation.
        let modd = p(MOD).min(1.0);
        let mv = &mut self.mod_v;
        mv[mf::MODE] = if v[MOD_MODE] as usize == 0 {
            mf::CHORUS as f32
        } else {
            mf::DRIFT as f32
        };
        mv[mf::DEPTH] = 30.0 + 70.0 * modd;
        mv[mf::RATE] = 0.15 + 0.6 * modd;
        mv[mf::MIX] = 100.0 * modd * 0.5;
        mv[mf::LOW_KEEP] = 180.0;
        if modd > 0.0 || self.gains[3].0 > 1e-4 {
            self.gains[3].0 = modd;
            self.modfx.process(&self.mod_v, t, ml, mr);
        }
        // Space: the convolution rooms; then Freeze over the whole mix.
        self.x.space(v, k, ml, mr);
        {
            let [fa, fb] = &mut self.a;
            fa[..n].copy_from_slice(ml);
            fb[..n].copy_from_slice(mr);
            self.x.freeze(v, 2, &fa[..n], &fb[..n], ml, mr);
        }
        // Sweep: a band-tinted low-pass that moves with the song.
        let sweep = self.gains[4].to(p(SWEEP).min(1.0), k);
        let rate = SYNC_BEATS[(v[SWEEP_RATE] as usize).min(SYNC_BEATS.len() - 1)];
        let trem = self.gains[5].to(p(TREM).min(1.0), k);
        let trate = SYNC_BEATS[(v[TREM_RATE] as usize).min(SYNC_BEATS.len() - 1)];
        let beat_step = bpm / 60.0 / sr as f64;
        if sweep > 1e-4 {
            // Coefficients every 16 samples.
            let mut i = 0;
            while i < n {
                let b = beats + i as f64 * beat_step;
                let ph = (b / rate).fract();
                let lfo = (std::f64::consts::TAU * ph).sin() as f32;
                let fc = (v[SWEEP_CENTER] * (2.5 * sweep * lfo).exp2()).clamp(40.0, 16000.0);
                let c = svf_coefs(sr, fc, 0.6);
                let end = (i + 16).min(n);
                for s in i..end {
                    let (lo, bp) = self.sweep[0].tick(ml[s], &c);
                    let (lo2, bp2) = self.sweep[1].tick(mr[s], &c);
                    let wl = lo + 0.5 * bp;
                    let wr = lo2 + 0.5 * bp2;
                    ml[s] += (wl - ml[s]) * sweep;
                    mr[s] += (wr - mr[s]) * sweep;
                }
                i = end;
            }
        }
        if trem > 1e-4 {
            for i in 0..n {
                let b = beats + i as f64 * beat_step;
                let ph = (b / trate).fract();
                let s = 0.5 + 0.5 * (std::f64::consts::TAU * ph).sin() as f32;
                let g = 1.0 - 0.9 * trem * s;
                ml[i] *= g;
                mr[i] *= g;
            }
        }
        self.x.breath(v, k, beats, beat_step, ml, mr);
        // Tape: saturation, wow and flutter, hiss.
        let tape = FxParams {
            tape_drive: (p(TAPE).min(1.0) * (0.6 + 0.4 * dark)).min(1.0),
            tape_mix: 1.0,
            ..FxParams::default()
        };
        self.tape.process(&tape, ml, mr);
        let wow = self.gains[6].to(p(WOW).min(1.0), k);
        let flut = self.gains[7].to(p(FLUTTER).min(1.0), k);
        let dt = n as f32 / sr;
        let walk = self.wow_walk.step(&mut self.wow_rng, dt, 2.5) - 0.5;
        let base = WOW_MS * 0.001 * sr;
        for i in 0..n {
            self.wow_buf[0][self.wow_w] = ml[i];
            self.wow_buf[1][self.wow_w] = mr[i];
            if wow > 1e-4 || flut > 1e-4 {
                self.flutter_ph += 7.3 / sr;
                if self.flutter_ph >= 1.0 {
                    self.flutter_ph -= 1.0;
                }
                let f = (std::f32::consts::TAU * self.flutter_ph).sin();
                let d = base * (1.0 + 0.85 * wow * 2.0 * walk + 0.12 * flut * f);
                let d = d.clamp(1.0, (WOW_LEN - 4) as f32);
                let pos = self.wow_w as f32 - d;
                let pos = if pos < 0.0 { pos + WOW_LEN as f32 } else { pos };
                // `pos` can round up to WOW_LEN itself: wrap the index.
                let fl = pos.floor();
                let fr = pos - fl;
                let i0 = (fl as usize) & (WOW_LEN - 1);
                let i1 = (i0 + 1) & (WOW_LEN - 1);
                let mix = (wow.max(flut) * 4.0).min(1.0);
                for (c, x) in [&mut ml[i], &mut mr[i]].into_iter().enumerate() {
                    let b = &self.wow_buf[c];
                    let y = b[i0] + (b[i1] - b[i0]) * fr;
                    *x += (y - *x) * mix;
                }
            }
            self.wow_w = (self.wow_w + 1) & (WOW_LEN - 1);
        }
        // Hiss follows the instrument: it fades out after everything is
        // silent, so the plugin can rest.
        if sounding {
            self.hiss_env = 1.0;
        } else {
            self.hiss_env = (self.hiss_env - dt / 3.0).max(0.0);
        }
        let hiss = p(HISS).min(1.0) * self.hiss_env;
        let hg = self.gains[8].to(hiss, k);
        if hg > 1e-5 {
            let g = db_to_gain(-66.0 + 22.0 * hg) * hg.sqrt();
            for i in 0..n {
                for c in 0..2 {
                    let w = self.hiss_rng.bi();
                    self.hiss_lp[c] += 0.45 * (w - self.hiss_lp[c]);
                    let x = (w - 0.6 * self.hiss_lp[c]) * g;
                    if c == 0 {
                        ml[i] += x;
                    } else {
                        mr[i] += x;
                    }
                }
            }
        }
        // Darkness: a low-pass from the air down and a little more weight.
        let dk = self.gains[9].to(dark, k);
        if dk > 1e-4 {
            let fc = 18000.0 * (-3.6 * dk).exp2();
            let c = svf_coefs(sr, fc, 1.0);
            let shelf = 4.0 * dk;
            if (shelf - self.shelf_db).abs() > 0.05 {
                self.shelf_db = shelf;
                for b in self.shelf.iter_mut() {
                    b.design(Shape::LowShelf, sr, 120.0, 0.7, shelf);
                }
            }
            // Faded in over the first 2 %: the filters start from rest when
            // Darkness leaves 0, and their first samples must not click.
            let w = (dk * 50.0).min(1.0);
            for i in 0..n {
                let a = self.dark_lp[0].tick(ml[i], &c).0;
                let b = self.dark_lp[1].tick(mr[i], &c).0;
                let (a, b) = (self.shelf[0].tick(a), self.shelf[1].tick(b));
                ml[i] += (a - ml[i]) * w;
                mr[i] += (b - mr[i]) * w;
            }
        }
        // Width, master level and the limiter.
        let width = self.gains[10].to((v[WIDTH] * 0.01).clamp(0.0, 1.5), k);
        let master = if v[MASTER] <= -59.9 {
            0.0
        } else {
            db_to_gain(v[MASTER])
        };
        let g0 = self.gains[11].0;
        let g1 = self.gains[11].to(master, k);
        let limit = v[LIMITER] > 0.5;
        let rel = (-1.0 / (0.15 * sr)).exp();
        let ceil = db_to_gain(-0.3);
        let mut red = 1.0f32;
        let mut sq = [0.0f32; 2];
        let mut pk = [0.0f32; 2];
        for i in 0..n {
            let tt = (i + 1) as f32 / n as f32;
            let g = g0 + (g1 - g0) * tt;
            let m = 0.5 * (ml[i] + mr[i]);
            let s = 0.5 * (ml[i] - mr[i]) * width;
            let (mut a, mut b) = ((m + s) * g, (m - s) * g);
            if limit {
                let x = a.abs().max(b.abs());
                let want = if x > ceil { ceil / x } else { 1.0 };
                self.lim_env = if want < self.lim_env {
                    want
                } else {
                    want + (self.lim_env - want) * rel
                };
                a *= self.lim_env;
                b *= self.lim_env;
                red = red.min(self.lim_env);
            }
            let a = if a.is_finite() {
                a.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let b = if b.is_finite() {
                b.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            ml[i] = a;
            mr[i] = b;
            sq[0] += a * a;
            sq[1] += b * b;
            pk[0] = pk[0].max(a.abs());
            pk[1] = pk[1].max(b.abs());
        }
        self.reduction_db = -20.0 * red.max(1e-6).log10();
        let mk = 1.0 - (-dt / 0.3).exp();
        for c in 0..2 {
            let ms = sq[c] / n.max(1) as f32;
            self.meter[c] = (self.meter[c] * self.meter[c]
                + (ms - self.meter[c] * self.meter[c]) * mk)
                .max(0.0)
                .sqrt();
            self.peak[c] = self.peak[c].max(pk[c]);
        }
    }
}
