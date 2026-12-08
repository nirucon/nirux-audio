//! Small DSP pieces the modules share: delay lines, a TPT state-variable
//! filter, a band-pass, envelope followers and soft limiting.

/// The modules are driven in sub-blocks of this many samples: controls are
/// read and coefficients designed once per sub-block.
pub const SUB: usize = 32;

/// A rational tanh, exact at 0 and within 2 % up to |x| = 3.
#[inline]
pub fn tanh_fast(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Linear up to `knee`, then bends smoothly towards `knee + 0.5`.
#[inline]
pub fn soft_limit(x: f32, knee: f32) -> f32 {
    let a = x.abs();
    if a <= knee {
        x
    } else {
        let over = (a - knee) * 2.0;
        (knee + 0.5 * tanh_fast(over)).copysign(x)
    }
}

/// A uniform random number in 0..1 from the kit's noise.
#[inline]
pub fn rand01(n: &mut niruaudio::dsp::Noise) -> f32 {
    0.5 + 0.5 * n.next()
}

/// A delay line of any length; `tap(0)` is the sample pushed last.
pub struct Line {
    pub buf: Vec<f32>,
    w: usize,
}

impl Line {
    pub fn new(len: usize) -> Self {
        Line {
            buf: vec![0.0; len.max(4)],
            w: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.w += 1;
        if self.w >= self.buf.len() {
            self.w = 0;
        }
        self.buf[self.w] = x;
    }

    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        let n = self.buf.len();
        let d = d.min(n - 1);
        let i = if d <= self.w {
            self.w - d
        } else {
            self.w + n - d
        };
        self.buf[i]
    }

    /// A fractional delay, linear interpolation.
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.buf.len() - 3) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.tap(i);
        let b = self.tap(i + 1);
        a + (b - a) * f
    }

    /// A fractional delay, 4-point Hermite interpolation (for pitch).
    #[inline]
    pub fn read_cubic(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, (self.buf.len() - 4) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let xm1 = self.tap(i - 1);
        let x0 = self.tap(i);
        let x1 = self.tap(i + 1);
        let x2 = self.tap(i + 2);
        let c = (x1 - xm1) * 0.5;
        let v = x0 - x1;
        let w = c + v;
        let a = w + v + (x2 - x0) * 0.5;
        let b = w + a;
        ((a * f - b) * f + c) * f + x0
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.w = 0;
    }
}

/// Zero a sequence of buffers a little at a time (`budget` samples per
/// call), so a module that was switched off is clean before it is used
/// again without one long memset on the audio thread. Returns true when
/// everything is clear.
pub fn clear_some<'a>(
    bufs: impl Iterator<Item = &'a mut [f32]>,
    pos: &mut usize,
    budget: usize,
) -> bool {
    let mut base = 0usize;
    let mut left = budget;
    for b in bufs {
        let n = b.len();
        if *pos < base + n {
            if left == 0 {
                return false;
            }
            let start = *pos - base;
            // `left` may be usize::MAX (clear everything now): no overflow.
            let end = start + left.min(n - start);
            b[start..end].fill(0.0);
            left -= end - start;
            *pos = base + end;
            if end < n {
                return false;
            }
        }
        base += n;
    }
    true
}

/// A Schroeder all-pass on a delay line (`g` the gain).
#[inline]
pub fn allpass(line: &mut Line, d: f32, g: f32, x: f32) -> f32 {
    let delayed = line.read(d);
    let w = x + g * delayed;
    line.push(w);
    delayed - g * w
}

/// A state-variable filter in the topology-preserving form (stable when
/// its frequency moves every sample).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    pub k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, f: f32, q: f32) {
        let g = (std::f32::consts::PI * f.clamp(5.0, sr * 0.45) / sr).tan();
        self.k = 1.0 / q.max(0.05);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Low-pass, band-pass (peak 1/k) and high-pass outputs.
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - self.k * v1 - v2)
    }

    /// The band-pass with 0 dB at its centre.
    #[inline]
    pub fn bp(&mut self, x: f32) -> f32 {
        let k = self.k;
        self.tick(x).1 * k
    }

    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.tick(x).0
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// A one-pole low-pass with a cutoff in Hz.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp1 {
    a: f32,
    pub z: f32,
}

impl Lp1 {
    pub fn set(&mut self, sr: f32, f: f32) {
        let f = f.clamp(1.0, sr * 0.49);
        self.a = 1.0 - (-std::f32::consts::TAU * f / sr).exp();
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
    /// The high-pass that is left over.
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.tick(x)
    }
}

/// A peak follower with attack and release times.
#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    att: f32,
    rel: f32,
    pub v: f32,
}

impl Env {
    pub fn new(sr: f32, attack_ms: f32, release_ms: f32) -> Self {
        Env {
            att: niruaudio::dsp::time_coef(sr, attack_ms),
            rel: niruaudio::dsp::time_coef(sr, release_ms),
            v: 0.0,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let k = if a > self.v { self.att } else { self.rel };
        self.v += k * (a - self.v);
        if self.v < 1e-9 {
            self.v = 0.0;
        }
        self.v
    }
}

/// A slow random value (smoothed sample and hold) in -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Drift {
    noise: niruaudio::dsp::Noise,
    target: f32,
    pub v: f32,
    count: u32,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        Drift {
            noise: niruaudio::dsp::Noise::new(seed),
            target: 0.0,
            v: 0.0,
            count: 0,
        }
    }
    /// Advance by one sample; a new target every `period` samples, reached
    /// with the one-pole coefficient `k`.
    #[inline]
    pub fn tick(&mut self, period: u32, k: f32) -> f32 {
        if self.count == 0 {
            self.target = self.noise.next();
            self.count = period.max(1);
        }
        self.count -= 1;
        self.v += k * (self.target - self.v);
        self.v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_delay_exactly() {
        let mut l = Line::new(10);
        for i in 0..20 {
            l.push(i as f32);
        }
        assert_eq!(l.tap(0), 19.0);
        assert_eq!(l.tap(3), 16.0);
        assert!((l.read(2.5) - 16.5).abs() < 1e-6);
        assert!((l.read_cubic(2.5) - 16.5).abs() < 1e-4);
    }

    #[test]
    fn clearing_in_pieces_clears_everything() {
        let mut a = [1.0f32; 10];
        let mut b = [1.0f32; 7];
        let mut pos = 0;
        let mut calls = 0;
        while !clear_some([&mut a[..], &mut b[..]].into_iter(), &mut pos, 4) {
            calls += 1;
            assert!(calls < 10);
        }
        assert!(a.iter().chain(&b).all(|v| *v == 0.0));
    }

    #[test]
    fn clearing_everything_at_once_does_not_overflow() {
        let mut a = [1.0f32; 10];
        let mut b = [1.0f32; 7];
        let mut pos = 3;
        assert!(clear_some(
            [&mut a[..], &mut b[..]].into_iter(),
            &mut pos,
            usize::MAX
        ));
        assert!(a[3..].iter().chain(&b).all(|v| *v == 0.0));
    }

    #[test]
    fn soft_limit_is_transparent_below_the_knee() {
        assert_eq!(soft_limit(0.5, 0.9), 0.5);
        assert!(soft_limit(10.0, 0.9) <= 1.4);
        assert_eq!(tanh_fast(0.0), 0.0);
    }
}
