//! One track of the four: its source, then the strip of a small cassette
//! console: a low-pass filter, two effect slots, trim, a three-band EQ,
//! pan and fader, mute and solo, and two sends (A, the master reverb; B,
//! the master tape delay). The mod wheel and aftertouch move a macro or
//! the filter; the sustain pedal holds note-offs.
use crate::engine::Global;
use crate::fxslot::FxSlot;
use crate::params::*;
use crate::sources::{Play, SampleRef, SourceBank};
use niruaudio::dsp::{db_to_gain, Biquad, Shape};
use niruaudio::engines::drone::dsp::{svf_coefs, Svf};

/// What a synthesized source gains at the trim, after its effects (dB):
/// a chord at the default macros then sits near -12 LUFS before the
/// fader, so Init plays near -18 LUFS and the presets need little trim.
pub const SOURCE_GAIN_DB: f32 = 8.0;

pub struct TrackCtx<'a> {
    pub g: &'a Global,
}

/// A value glided toward its target once per slice (no zipper noise).
#[derive(Clone, Copy)]
struct Glide {
    v: f32,
    init: bool,
}

impl Glide {
    const fn new() -> Self {
        Glide {
            v: 0.0,
            init: false,
        }
    }
    /// One step toward `t` with coefficient `k`; returns (start, end) for
    /// a linear ramp over the slice.
    #[inline]
    fn step(&mut self, t: f32, k: f32) -> (f32, f32) {
        if !self.init {
            self.v = t;
            self.init = true;
        }
        let a = self.v;
        self.v += (t - self.v) * k;
        if (self.v - t).abs() < 1e-6 {
            self.v = t;
        }
        (a, self.v)
    }
}

pub struct Track {
    sr: f32,
    pub idx: usize,
    pub src: Box<SourceBank>,
    fx: [Box<FxSlot>; 2],
    svf: [Svf; 2],
    low: [Biquad; 2],
    mid: [Biquad; 2],
    high: [Biquad; 2],
    eq_key: [f32; 4],
    cut: Glide,
    gl: Glide,
    gr: Glide,
    ga: Glide,
    gb: Glide,
    trim: Glide,
    held: [bool; 128],
    nheld: usize,
    sustain: bool,
    sustained: [bool; 128],
    wheel: f32,
    pressure: f32,
    bend: f32,
    seed: u32,
}

impl Track {
    pub fn new(sr: f32, idx: usize) -> Self {
        let seed = 0x4d17_0000 ^ (idx as u32 * 0x9e37);
        Track {
            sr,
            idx,
            src: SourceBank::new(sr, idx),
            fx: [
                Box::new(FxSlot::new(sr, seed ^ 0x11)),
                Box::new(FxSlot::new(sr, seed ^ 0x22)),
            ],
            svf: [Svf::default(); 2],
            low: [Biquad::default(); 2],
            mid: [Biquad::default(); 2],
            high: [Biquad::default(); 2],
            eq_key: [f32::NAN; 4],
            cut: Glide::new(),
            gl: Glide::new(),
            gr: Glide::new(),
            ga: Glide::new(),
            gb: Glide::new(),
            trim: Glide::new(),
            held: [false; 128],
            nheld: 0,
            sustain: false,
            sustained: [false; 128],
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            seed,
        }
    }

    pub fn reset(&mut self) {
        self.src.reset();
        for f in self.fx.iter_mut() {
            f.reset();
        }
        for i in 0..2 {
            self.svf[i].reset();
            self.low[i].reset();
            self.mid[i].reset();
            self.high[i].reset();
        }
        self.held = [false; 128];
        self.nheld = 0;
        self.sustain = false;
        self.sustained = [false; 128];
    }

    pub fn idle(&self) -> bool {
        self.src.idle() && self.fx.iter().all(|f| f.idle())
    }

    pub fn held(&self) -> usize {
        self.nheld
    }

    pub fn tail_s(&self, v: &[f32]) -> f32 {
        let p = self.play(
            v,
            &Global {
                bpm: 120.0,
                beats: 0.0,
                playing: false,
                bar_beats: 4.0,
                any_solo: false,
                bend_semis: 2.0,
            },
        );
        let fx = self
            .fx
            .iter()
            .enumerate()
            .map(|(i, f)| f.tail_s(v[tp(self.idx, if i == 0 { T_FX1 } else { T_FX2 })] as usize))
            .fold(0.0f32, f32::max);
        self.src.tail_s(&p) + fx
    }

    /// New Tape Loop audio; returns the old one (freed by the loader).
    pub fn swap_sample(&mut self, s: SampleRef) -> SampleRef {
        self.src.swap_sample(s)
    }

    /// The macros with the wheel and aftertouch on top (0..1 each), and
    /// the filter's extra octaves.
    fn mods(&self, v: &[f32]) -> ([f32; 4], f32) {
        let mut m = [
            v[tp(self.idx, T_DARKNESS)] * 0.01,
            v[tp(self.idx, T_MOTION)] * 0.01,
            v[tp(self.idx, T_LENGTH)] * 0.01,
            v[tp(self.idx, T_TEXTURE)] * 0.01,
        ];
        let mut oct = 0.0;
        for (target, amount) in [
            (v[tp(self.idx, T_WHEEL)] as usize, self.wheel),
            (v[tp(self.idx, T_PRESSURE)] as usize, self.pressure),
        ] {
            match target {
                1..=4 => m[target - 1] = (m[target - 1] + amount).min(1.0),
                5 => oct += 4.0 * amount,
                _ => {}
            }
        }
        (m, oct)
    }

    /// What the source needs for this slice.
    pub fn play(&self, v: &[f32], g: &Global) -> Play {
        let t = self.idx;
        let (m, _) = self.mods(v);
        Play {
            source: (v[tp(t, T_SOURCE)] as usize).min(SOURCES.len() - 1),
            variant: (v[tp(t, T_VARIANT)] as usize).min(5),
            darkness: m[0],
            motion: m[1],
            length: m[2],
            texture: m[3],
            attack: v[tp(t, T_ATTACK)] * 0.001,
            decay: v[tp(t, T_DECAY)] * 0.001,
            sustain: v[tp(t, T_SUSTAIN)] * 0.01,
            release: v[tp(t, T_RELEASE)] * 0.001,
            octave: v[tp(t, T_OCTAVE)] as i32 - 3,
            tune: v[tp(t, T_TUNE)],
            bend: self.bend * g.bend_semis,
            poly: POLY_N[(v[tp(t, T_POLY)] as usize).min(POLY_N.len() - 1)],
            glide: v[tp(t, T_GLIDE)] * 0.001,
            legato: v[tp(t, T_LEGATO)] >= 0.5,
            velocity: v[tp(t, T_VELOCITY)] * 0.01,
            bpm: g.bpm,
            beats: g.beats,
            playing: g.playing,
            bar_beats: g.bar_beats,
            seed: self.seed,
        }
    }

    pub fn note_on(&mut self, v: &[f32], key: u8, vel: f32) {
        let k = key as usize & 127;
        if self.sustained[k] {
            // The pedal held it: end the old one before it sounds again.
            self.sustained[k] = false;
            let p = self.play_quick(v);
            self.src.note_off(&p, key);
        }
        if !self.held[k] {
            self.held[k] = true;
            self.nheld += 1;
        }
        let p = self.play_quick(v);
        self.src.note_on(&p, key, vel);
    }

    pub fn note_off(&mut self, v: &[f32], key: u8) {
        let k = key as usize & 127;
        if self.held[k] {
            self.held[k] = false;
            self.nheld -= 1;
        }
        if self.sustain {
            self.sustained[k] = true;
            return;
        }
        let p = self.play_quick(v);
        self.src.note_off(&p, key);
    }

    pub fn sustain(&mut self, v: &[f32], on: bool) {
        self.sustain = on;
        if !on {
            let p = self.play_quick(v);
            for k in 0..128 {
                if self.sustained[k] {
                    self.sustained[k] = false;
                    if !self.held[k] {
                        self.src.note_off(&p, k as u8);
                    }
                }
            }
        }
    }

    /// CC 123: every note ends with its release.
    pub fn notes_off(&mut self) {
        self.held = [false; 128];
        self.nheld = 0;
        self.sustained = [false; 128];
        self.sustain = false;
        self.src.notes_off();
    }

    /// CC 120 and panic: everything stops at once.
    pub fn kill(&mut self) {
        self.notes_off();
        self.src.kill();
        for f in self.fx.iter_mut() {
            f.reset();
        }
    }

    pub fn bend(&mut self, b: f32) {
        self.bend = b.clamp(-1.0, 1.0);
    }
    pub fn wheel(&mut self, x: f32) {
        self.wheel = x.clamp(0.0, 1.0);
    }
    pub fn pressure(&mut self, x: f32) {
        self.pressure = x.clamp(0.0, 1.0);
    }

    fn play_quick(&self, v: &[f32]) -> Play {
        self.play(
            v,
            &Global {
                bpm: 120.0,
                beats: 0.0,
                playing: false,
                bar_beats: 4.0,
                any_solo: false,
                bend_semis: 2.0,
            },
        )
    }

    /// Render a slice into `l`/`r` (post fader) and add the sends.
    pub fn render(
        &mut self,
        v: &[f32],
        ctx: &TrackCtx,
        l: &mut [f32],
        r: &mut [f32],
        send_a: (&mut [f32], &mut [f32]),
        send_b: (&mut [f32], &mut [f32]),
    ) {
        let n = l.len();
        let t = self.idx;
        let g = ctx.g;
        let p = self.play(v, g);
        self.src.render(&p, l, r);

        // Smoothing: about 20 ms whatever the slice length.
        let k = 1.0 - (-(n as f32) / (0.02 * self.sr)).exp();

        // The filter (the Filter knob, opened by a wheel or aftertouch).
        let (_, oct) = self.mods(v);
        let cut_t = (v[tp(t, T_CUTOFF)] * 2f32.powf(oct)).clamp(30.0, 18000.0);
        let (c0, c1) = self.cut.step(cut_t.ln(), k);
        let reso = v[tp(t, T_RESO)] * 0.01;
        let damp = 2.0 - 1.9 * reso.clamp(0.0, 1.0);
        if c0 < 9.79 || c1 < 9.79 || reso > 0.02 {
            // 18 kHz is ln 9.798: under it (or with resonance) filter.
            let ca = svf_coefs(self.sr, c0.exp(), damp);
            let cb = svf_coefs(self.sr, c1.exp(), damp);
            let inv = 1.0 / n as f32;
            for i in 0..n {
                let f = i as f32 * inv;
                let c = [
                    ca[0] + (cb[0] - ca[0]) * f,
                    ca[1] + (cb[1] - ca[1]) * f,
                    ca[2] + (cb[2] - ca[2]) * f,
                    damp,
                ];
                l[i] = self.svf[0].tick(l[i], &c).0;
                r[i] = self.svf[1].tick(r[i], &c).0;
            }
        }

        // The effect slots.
        let fxctx = crate::fxslot::FxCtx {
            bpm: g.bpm,
            motion: p.motion,
            texture: p.texture,
        };
        self.fx[0].process(
            v[tp(t, T_FX1)] as usize,
            v[tp(t, T_FX1_AMT)] * 0.01,
            &fxctx,
            l,
            r,
        );
        self.fx[1].process(
            v[tp(t, T_FX2)] as usize,
            v[tp(t, T_FX2_AMT)] * 0.01,
            &fxctx,
            l,
            r,
        );

        // Trim and EQ.
        // The synthesized sources gain SOURCE_GAIN_DB after their effects;
        // a Tape Loop stays at unity, so a bounce plays back as recorded.
        let gain = if v[tp(t, T_SOURCE)] as usize == SRC_TAPE {
            0.0
        } else {
            SOURCE_GAIN_DB
        };
        let (t0, t1) = self.trim.step(db_to_gain(v[tp(t, T_TRIM)] + gain), k);
        let key = [
            v[tp(t, T_EQ_LOW)],
            v[tp(t, T_EQ_MID)],
            v[tp(t, T_EQ_HIGH)],
            v[tp(t, T_MID_FREQ)],
        ];
        if key != self.eq_key {
            for c in 0..2 {
                self.low[c].design(Shape::LowShelf, self.sr, 120.0, 0.7, key[0]);
                self.mid[c].design(Shape::Peak, self.sr, key[3], 0.9, key[1]);
                self.high[c].design(Shape::HighShelf, self.sr, 6000.0, 0.7, key[2]);
            }
            self.eq_key = key;
        }
        let eq_on = key[0] != 0.0 || key[1] != 0.0 || key[2] != 0.0;
        let inv = 1.0 / n as f32;
        for i in 0..n {
            let gtrim = t0 + (t1 - t0) * i as f32 * inv;
            let (mut a, mut b) = (l[i] * gtrim, r[i] * gtrim);
            if eq_on {
                a = self.high[0].tick(self.mid[0].tick(self.low[0].tick(a)));
                b = self.high[1].tick(self.mid[1].tick(self.low[1].tick(b)));
            }
            l[i] = a;
            r[i] = b;
        }

        // Pan, fader, mute and solo; the sends after the fader.
        let muted = v[tp(t, T_MUTE)] >= 0.5 || (g.any_solo && v[tp(t, T_SOLO)] < 0.5);
        let fader = if muted || v[tp(t, T_FADER)] <= -59.9 {
            0.0
        } else {
            db_to_gain(v[tp(t, T_FADER)])
        };
        let pan = (v[tp(t, T_PAN)] * 0.01).clamp(-1.0, 1.0);
        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        // Equal power, 0 dB in the middle.
        let (pl, pr) = (
            ang.cos() * std::f32::consts::SQRT_2,
            ang.sin() * std::f32::consts::SQRT_2,
        );
        let (l0, l1) = self.gl.step(fader * pl.min(1.0), k);
        let (r0, r1) = self.gr.step(fader * pr.min(1.0), k);
        let (a0, a1) = self.ga.step(v[tp(t, T_SEND_A)] * 0.01, k);
        let (b0, b1) = self.gb.step(v[tp(t, T_SEND_B)] * 0.01, k);
        let (sal, sar) = send_a;
        let (sbl, sbr) = send_b;
        for i in 0..n {
            let f = i as f32 * inv;
            let a = l[i] * (l0 + (l1 - l0) * f);
            let b = r[i] * (r0 + (r1 - r0) * f);
            l[i] = a;
            r[i] = b;
            let sa = a0 + (a1 - a0) * f;
            let sb = b0 + (b1 - b0) * f;
            sal[i] += a * sa;
            sar[i] += b * sa;
            sbl[i] += a * sb;
            sbr[i] += b * sb;
        }
    }
}
