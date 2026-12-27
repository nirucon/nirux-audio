#![allow(clippy::needless_range_loop)]
//! GROTTO (1.3): a convolution reverb pedal that plays an impulse response
//! from a pack (`<pack>/irs/<stem>.wav`), and the post reverb's IR space.
//!
//! The IR is read, resampled to the host rate, trimmed and normalised on
//! the loader thread (`engine.rs`), and handed to the audio thread through
//! a mailbox like a NAM capture. It plays through NIRUSPACE's convolver
//! (`niruaudio::engines::space`): a non-uniformly partitioned convolver
//! (a direct head of 128 taps, then FFT partitions of 128, 1024 and 8192
//! samples whose work is spread evenly over each block), so it adds no
//! latency and its cost per host block stays flat whatever the IR's length.
//! Nothing allocates or locks on the audio thread.
//!
//! Knobs: LENGTH (trims the IR with a smooth fade, 3 % to all of it),
//! TONE (left of noon a low-pass on the wet, 20 kHz down to 1.2 kHz,
//! darker; right of noon a low cut, 20 Hz up to 600 Hz, thinner; noon is
//! exactly flat: both filters fade out), MIX (dry and wet both full at noon) and
//! PRE (a pre-delay of 0 to 250 ms). A stereo IR gives a true stereo wet
//! (left to left, right to right) where the slot has two sides (the loop
//! in DUAL, the post reverb); a mono slot plays the IR's mid, so it stays
//! mono safe. Without an IR (none chosen, or not fetched yet) the pedal
//! passes the dry signal.
use crate::engine::CH;
use niruaudio::dsp::{Biquad, Shape};
use niruaudio::engines::space::Convolver;

/// IRs are cut at this length (seconds).
pub const MAX_IR_SECS: f32 = 30.0;
/// The longest pre-delay, ms.
pub const PRE_MAX_MS: f32 = 250.0;
/// A new IR (another file, another length) crossfades in over this, ms.
const XFADE_MS: f32 = 80.0;
/// The wet of an IR normalised to unit energy, about 3 dB under the dry
/// at noon (like the other reverb pedals).
const WET_MAKEUP: f32 = 0.7;
/// The fade at the end of a trimmed IR starts this far into what is kept.
const FADE_FROM: f32 = 0.4;

/// GROTTO's LENGTH: the share of the IR that plays (3 % to all of it;
/// all of it, untouched, at the top).
pub fn length_share(knob: f32) -> f32 {
    let k = (knob / 100.0).clamp(0.0, 1.0);
    if k >= 0.9975 {
        1.0
    } else {
        0.03 + 0.97 * k * k
    }
}

/// GROTTO's PRE: 0 to 250 ms.
pub fn pre_ms(knob: f32) -> f32 {
    let k = (knob / 100.0).clamp(0.0, 1.0);
    PRE_MAX_MS * k * k
}

/// The LENGTH key the loader builds for (0.5 % steps of the knob).
pub fn length_key(knob: f32) -> i32 {
    (knob.clamp(0.0, 100.0) * 2.0).round() as i32
}

/// An impulse response as read: its channels (one or two) at the host
/// rate.
pub struct IrData {
    pub chans: Vec<Vec<f32>>,
    pub sr: f32,
}

impl IrData {
    /// Read a WAV and resample it to `sr` (longer than `MAX_IR_SECS`: cut).
    pub fn read(path: &str, sr: f32) -> Result<IrData, String> {
        use niruaudio::engines::nam::{resample, wav};
        let bytes = std::fs::read(path).map_err(|_| "cannot read IR".to_string())?;
        let w = wav::parse(&bytes)?;
        if w.channels.is_empty() || w.channels[0].is_empty() {
            return Err("empty IR".into());
        }
        let max = (MAX_IR_SECS * sr) as usize;
        let chans = w
            .channels
            .iter()
            .take(2)
            .map(|c| {
                let mut h = resample::offline(c, w.sample_rate, sr.round() as u32);
                h.truncate(max);
                h.iter_mut()
                    .for_each(|v| *v = if v.is_finite() { *v } else { 0.0 });
                h
            })
            .collect();
        Ok(IrData { chans, sr })
    }

    pub fn from_channels(chans: Vec<Vec<f32>>, sr: f32) -> IrData {
        IrData { chans, sr }
    }

    pub fn len(&self) -> usize {
        self.chans.iter().map(|c| c.len()).max().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn secs(&self) -> f32 {
        self.len() as f32 / self.sr
    }

    /// The filters a slot with `sides` sides plays (one: the IR's mid;
    /// two: both channels of a stereo IR, or the one of a mono IR), scaled
    /// so the whole IR has unit energy, then trimmed to `share` of it with
    /// a raised cosine fade over its last 60 %.
    pub fn filters(&self, share: f32, sides: usize) -> Vec<Vec<f32>> {
        let n = self.len().max(1);
        let pad = |c: &Vec<f32>| {
            let mut v = c.clone();
            v.resize(n, 0.0);
            v
        };
        let mut fs: Vec<Vec<f32>> = if self.chans.len() >= 2 && sides < 2 {
            let (a, b) = (pad(&self.chans[0]), pad(&self.chans[1]));
            vec![a.iter().zip(&b).map(|(x, y)| 0.5 * (x + y)).collect()]
        } else if self.chans.len() >= 2 {
            vec![pad(&self.chans[0]), pad(&self.chans[1])]
        } else {
            vec![pad(&self.chans[0])]
        };
        // Unit energy over the whole IR (so LENGTH shortens, not quietens).
        let e = fs
            .iter()
            .map(|f| f.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>())
            .sum::<f64>()
            / fs.len() as f64;
        let g = if e > 1e-20 {
            (WET_MAKEUP as f64 / e.sqrt()) as f32
        } else {
            0.0
        };
        let share = share.clamp(0.0, 1.0);
        let keep = if share >= 1.0 {
            n
        } else {
            ((n as f32 * share).ceil() as usize).clamp(1, n)
        };
        let from = ((keep as f32) * FADE_FROM) as usize;
        for f in fs.iter_mut() {
            f.truncate(keep);
            for v in f.iter_mut() {
                *v *= g;
            }
            if keep < n && keep > from + 1 {
                let span = (keep - from) as f32;
                for (i, v) in f[from..].iter_mut().enumerate() {
                    let t = (i as f32 + 1.0) / span;
                    *v *= 0.5 + 0.5 * (std::f32::consts::PI * t.min(1.0)).cos();
                }
            }
        }
        fs
    }
}

/// An IR ready to play: its convolver, what it was built from, and its
/// length.
pub struct IrBox {
    pub conv: Convolver,
    /// The reference ("pack/stem" or a file) and the LENGTH key.
    pub r: String,
    pub key: i32,
    /// Seconds that play, and the whole IR's.
    pub secs: f32,
    pub full_secs: f32,
    pub stereo: bool,
}

impl IrBox {
    pub fn build(data: &IrData, share: f32, sides: usize, r: &str, key: i32) -> Box<IrBox> {
        let fs = data.filters(share, sides);
        let stereo = fs.len() == 2;
        let secs = fs[0].len() as f32 / data.sr;
        Box::new(IrBox {
            conv: Convolver::new(&fs),
            r: r.to_string(),
            key,
            secs,
            full_secs: data.secs(),
            stereo,
        })
    }
}

/// A slot's IR player (wet only): pre-delay, the convolver (and the one
/// fading out), tone.
pub struct IrVerb {
    sr: f32,
    sides: usize,
    pub cur: Option<Box<IrBox>>,
    /// The IR fading out (still convolving), and the one to hand back.
    prev: Option<Box<IrBox>>,
    pub spent: Option<Box<IrBox>>,
    /// An IR that waits for the running crossfade.
    next: Option<Box<IrBox>>,
    pub pending: bool,
    fade: usize,
    fade_len: usize,
    // Pre-delay.
    buf: [Vec<f32>; 2],
    mask: usize,
    w: usize,
    pre: f32,
    pre_t: f32,
    pre_k: f32,
    // Tone.
    lp: [Biquad; 2],
    hp: [Biquad; 2],
    tone: f32,
    tone_t: f32,
    tone_set: f32,
    /// How much of each filter runs (both fade out at noon, so TONE at
    /// noon is exactly flat), and how fast that changes.
    lp_w: f32,
    hp_w: f32,
    w_k: f32,
}

impl IrVerb {
    pub fn new(sr: f32, sides: usize) -> IrVerb {
        let len = ((PRE_MAX_MS * 0.001 * sr) as usize + CH + 4).next_power_of_two();
        let sides = sides.clamp(1, 2);
        let mut v = IrVerb {
            sr,
            sides,
            cur: None,
            prev: None,
            spent: None,
            next: None,
            pending: false,
            fade: 0,
            fade_len: ((XFADE_MS * 0.001 * sr) as usize).max(1),
            buf: [vec![0.0; len], vec![0.0; if sides > 1 { len } else { 0 }]],
            mask: len - 1,
            w: 0,
            pre: 0.0,
            pre_t: 0.0,
            pre_k: 1.0 - (-1.0 / (0.06 * sr)).exp(),
            lp: [Biquad::default(); 2],
            hp: [Biquad::default(); 2],
            tone: 0.5,
            tone_t: 0.5,
            tone_set: f32::NAN,
            lp_w: 0.0,
            hp_w: 0.0,
            w_k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
        };
        v.design();
        v
    }

    pub fn reset(&mut self) {
        for b in self.buf.iter_mut() {
            b.fill(0.0);
        }
        if let Some(c) = self.cur.as_mut() {
            c.conv.reset();
        }
        if self.prev.is_some() {
            // Nothing more of the old one is heard.
            self.fade = 0;
            if self.spent.is_none() {
                self.spent = self.prev.take();
            }
        }
        for f in self.lp.iter_mut().chain(self.hp.iter_mut()) {
            f.reset();
        }
    }

    /// Whether an IR plays (or is about to).
    pub fn has_ir(&self) -> bool {
        self.cur.is_some() || (self.pending && self.next.is_some())
    }

    /// The reference and LENGTH key of what plays (or waits).
    pub fn wanted(&self) -> Option<(&str, i32)> {
        match (&self.next, &self.cur) {
            (Some(n), _) if self.pending => Some((n.r.as_str(), n.key)),
            (_, Some(c)) if !self.pending => Some((c.r.as_str(), c.key)),
            _ => None,
        }
    }

    /// Seconds that play (0 without an IR).
    pub fn secs(&self) -> f32 {
        self.cur.as_ref().map(|c| c.secs).unwrap_or(0.0)
    }

    /// TONE and PRE (0..1 and ms), once per block.
    pub fn set(&mut self, tone: f32, pre_ms: f32, snap: bool) {
        self.tone_t = tone.clamp(0.0, 1.0);
        self.pre_t = (pre_ms * 0.001 * self.sr).clamp(0.0, (self.mask + 1 - CH - 2) as f32);
        if snap {
            self.tone = self.tone_t;
            self.pre = self.pre_t;
            self.lp_w = if self.tone_t < 0.5 { 1.0 } else { 0.0 };
            self.hp_w = if self.tone_t > 0.5 { 1.0 } else { 0.0 };
        }
    }

    fn design(&mut self) {
        if self.tone == self.tone_set {
            return;
        }
        self.tone_set = self.tone;
        let t = self.tone;
        let nyq = 0.45 * self.sr;
        // Left of noon: the low-pass falls from 20 kHz to 1.2 kHz.
        let lp = if t < 0.5 {
            1200.0 * (20000.0f32 / 1200.0).powf(t / 0.5)
        } else {
            20000.0
        };
        // Right of noon: the low cut rises from 20 Hz to 600 Hz.
        let hp = if t > 0.5 {
            20.0 * 30f32.powf((t - 0.5) / 0.5)
        } else {
            20.0
        };
        for c in 0..2 {
            self.lp[c].design(Shape::LowPass, self.sr, lp.min(nyq), 0.707, 0.0);
            self.hp[c].design(Shape::HighPass, self.sr, hp, 0.707, 0.0);
        }
    }

    /// An IR from the loader (None: none): crossfades in, at once when
    /// nothing plays.
    pub fn offer(&mut self, m: Option<Box<IrBox>>) {
        if self.prev.is_some() {
            // A crossfade runs: this one waits for it.
            self.next = m;
            self.pending = true;
            return;
        }
        self.pending = false;
        self.next = None;
        if self.cur.is_none() {
            self.cur = m;
            self.fade = 0;
            return;
        }
        self.prev = std::mem::replace(&mut self.cur, m);
        self.fade = self.fade_len;
    }

    /// Offline: what was handed back may be freed here.
    pub fn drop_spent(&mut self) {
        self.spent = None;
    }

    /// The wet of `l` (and `r`), in place, at the host rate; `l.len() <=
    /// CH`. With `r` and two sides the slot is stereo.
    pub fn wet(&mut self, l: &mut [f32], r: Option<&mut [f32]>) {
        let n = l.len().min(CH);
        let two = self.sides > 1 && r.is_some();
        let mut a = [0.0f32; CH];
        let mut b = [0.0f32; CH];
        // The pre-delay (a smoothed, interpolated read).
        let mask = self.mask;
        let rr = r;
        for k in 0..n {
            self.buf[0][self.w] = l[k];
            if two {
                if let Some(r) = rr.as_deref() {
                    self.buf[1][self.w] = r[k];
                }
            }
            self.pre += self.pre_k * (self.pre_t - self.pre);
            let d = self.pre;
            let di = d as usize;
            let fr = d - di as f32;
            let i0 = (self.w + mask + 1 - di) & mask;
            let i1 = (i0 + mask) & mask;
            let read = |buf: &Vec<f32>| buf[i0] + fr * (buf[i1] - buf[i0]);
            a[k] = read(&self.buf[0]);
            if two {
                b[k] = read(&self.buf[1]);
            }
            self.w = (self.w + 1) & mask;
        }
        // The convolvers.
        let mut ya = [0.0f32; CH];
        let mut yb = [0.0f32; CH];
        if let Some(c) = self.cur.as_mut() {
            ya[..n].copy_from_slice(&a[..n]);
            yb[..n].copy_from_slice(&b[..n]);
            c.conv.process(&mut ya[..n], &mut yb[..n]);
            if !two {
                yb = [0.0; CH];
            }
        }
        if let Some(p) = self.prev.as_mut() {
            let mut pa = a;
            let mut pb = b;
            p.conv.process(&mut pa[..n], &mut pb[..n]);
            let len = self.fade_len as f32;
            for k in 0..n {
                let t = if self.fade > 0 {
                    self.fade -= 1;
                    self.fade as f32 / len
                } else {
                    0.0
                };
                // t runs 1 -> 0: the old one's share falls.
                let w = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                ya[k] = pa[k] * (1.0 - w) + ya[k] * w;
                if two {
                    yb[k] = pb[k] * (1.0 - w) + yb[k] * w;
                }
            }
            if self.fade == 0 && self.spent.is_none() {
                self.spent = self.prev.take();
            }
        }
        if self.prev.is_none() && self.pending {
            let m = self.next.take();
            self.pending = false;
            self.offer(m);
        }
        // Tone (the knob glides per block).
        self.tone += 0.25 * (self.tone_t - self.tone);
        if (self.tone - self.tone_t).abs() < 1e-4 {
            self.tone = self.tone_t;
        }
        self.design();
        let (lp_t, hp_t) = (
            if self.tone_t < 0.5 { 1.0 } else { 0.0 },
            if self.tone_t > 0.5 { 1.0 } else { 0.0 },
        );
        let flat = lp_t == 0.0 && hp_t == 0.0 && self.lp_w < 1e-6 && self.hp_w < 1e-6;
        if flat {
            self.lp_w = 0.0;
            self.hp_w = 0.0;
            l[..n].copy_from_slice(&ya[..n]);
        } else {
            let sides = if two { 2 } else { 1 };
            let (lw0, hw0) = (self.lp_w, self.hp_w);
            for c in 0..sides {
                let y = if c == 0 { &mut ya } else { &mut yb };
                let (mut lw, mut hw) = (lw0, hw0);
                for v in y[..n].iter_mut() {
                    lw += self.w_k * (lp_t - lw);
                    hw += self.w_k * (hp_t - hw);
                    let a = *v + lw * (self.lp[c].tick(*v) - *v);
                    *v = a + hw * (self.hp[c].tick(a) - a);
                }
                if c == sides - 1 {
                    self.lp_w = lw;
                    self.hp_w = hw;
                }
            }
            l[..n].copy_from_slice(&ya[..n]);
        }
        if let Some(r) = rr {
            if two {
                r[..n].copy_from_slice(&yb[..n]);
            } else {
                r[..n].copy_from_slice(&l[..n]);
            }
        }
    }
}
