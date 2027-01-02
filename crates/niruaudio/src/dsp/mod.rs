//! Small, allocation-free DSP building blocks shared by the plugins.
pub mod fft;
pub mod oversample;
pub mod sos;

use std::f64::consts::PI;

#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    (db * (std::f32::consts::LN_10 / 20.0)).exp()
}

#[inline]
pub fn gain_to_db(g: f32) -> f32 {
    if g <= 1e-9 {
        -180.0
    } else {
        20.0 * g.log10()
    }
}

/// A linear ramp to a target over a fixed time; cheap and exact at the end.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    value: f32,
    target: f32,
    step: f32,
    left: u32,
    len: u32,
}

impl Ramp {
    pub fn new(v: f32) -> Self {
        Ramp {
            value: v,
            target: v,
            step: 0.0,
            left: 0,
            len: 1,
        }
    }

    /// Ramp time in samples.
    pub fn set_len(&mut self, samples: u32) {
        self.len = samples.max(1);
    }

    pub fn set(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.left = self.len;
            self.step = (target - self.value) / self.len as f32;
        }
    }

    pub fn reset(&mut self, v: f32) {
        self.value = v;
        self.target = v;
        self.left = 0;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 {
                self.target
            } else {
                self.value + self.step
            };
        }
        self.value
    }

    pub fn is_moving(&self) -> bool {
        self.left > 0
    }

    pub fn value(&self) -> f32 {
        self.value
    }
}

/// A transposed direct form II biquad (RBJ cookbook designs).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Biquad {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    LowPass,
    HighPass,
    Peak,
    LowShelf,
    HighShelf,
}

impl Biquad {
    /// The same coefficients and the same state, to the bit: two filters
    /// that are the same now give the same samples for the same input.
    pub fn same(&self, o: &Biquad) -> bool {
        let a = [
            self.b0, self.b1, self.b2, self.a1, self.a2, self.z1, self.z2,
        ];
        let b = [o.b0, o.b1, o.b2, o.a1, o.a2, o.z1, o.z2];
        a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    /// Move the coefficients toward a plain wire: `t` 0 keeps the filter,
    /// 1 passes the input through. The poles stay inside the unit circle
    /// (the stable region is convex and holds the wire), so a filter can
    /// fade in and out of a bypass without switching.
    pub fn toward_wire(&mut self, t: f32) {
        let k = 1.0 - t.clamp(0.0, 1.0);
        self.b0 = 1.0 + (self.b0 - 1.0) * k;
        self.b1 *= k;
        self.b2 *= k;
        self.a1 *= k;
        self.a2 *= k;
    }

    /// Design in place, keeping the state (smooth when called per block).
    pub fn design(&mut self, shape: Shape, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let sr = sr as f64;
        let f = (freq as f64).clamp(5.0, sr * 0.49);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let q = (q as f64).max(0.05);
        let alpha = s / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::HighPass => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::Peak => (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            ),
            Shape::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - sq),
                    (a + 1.0) + (a - 1.0) * c + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - sq,
                )
            }
            Shape::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - sq),
                    (a + 1.0) - (a - 1.0) * c + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - sq,
                )
            }
        };
        self.b0 = (b0 / a0) as f32;
        self.b1 = (b1 / a0) as f32;
        self.b2 = (b2 / a0) as f32;
        self.a1 = (a1 / a0) as f32;
        self.a2 = (a2 / a0) as f32;
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// The magnitude response at `freq` (for tests and drawing curves).
    pub fn magnitude(&self, sr: f32, freq: f32) -> f32 {
        let w = 2.0 * PI * freq as f64 / sr as f64;
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b0 as f64 + self.b1 as f64 * c1 + self.b2 as f64 * c2;
        let ni = self.b1 as f64 * s1 + self.b2 as f64 * s2;
        let dr = 1.0 + self.a1 as f64 * c1 + self.a2 as f64 * c2;
        let di = self.a1 as f64 * s1 + self.a2 as f64 * s2;
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt() as f32
    }
}

/// A one-pole low-pass, also used as a smoother (`coef_ms`).
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    pub a: f32,
    pub z: f32,
}

impl OnePole {
    pub fn set_freq(&mut self, sr: f32, freq: f32) {
        let f = freq.clamp(1.0, sr * 0.49);
        self.a = 1.0 - (-2.0 * std::f32::consts::PI * f / sr).exp();
    }

    /// Time constant in milliseconds.
    pub fn set_ms(&mut self, sr: f32, ms: f32) {
        self.a = time_coef(sr, ms);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
}

/// The per-sample coefficient of a one-pole with time constant `ms`.
pub fn time_coef(sr: f32, ms: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (ms * 0.001 * sr)).exp()
    }
}

/// A fast, deterministic noise source (xorshift32), uniform in -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Noise(seed.max(1))
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as i32) as f32 * (1.0 / 2147483648.0)
    }
}

/// A zeroed buffer of `n` samples whose every page has been written once
/// already, here (on the thread that makes it, never the audio thread).
/// `vec![0.0; n]` gets fresh pages from the kernel that are only mapped
/// at their first write: a delay line made that way takes a page fault on
/// the audio thread every 1024 samples its write head moves, for as long
/// as its first pass through the buffer lasts (seconds for a long delay).
pub fn touched_zeros(n: usize) -> Box<[f32]> {
    let mut v = vec![0.0f32; n].into_boxed_slice();
    prefault(&mut v);
    v
}

/// Write every page of `v` once (its own values), so later writes on the
/// audio thread take no page fault.
pub fn prefault<T: Copy>(v: &mut [T]) {
    let step = (4096 / std::mem::size_of::<T>().max(1)).max(1);
    let mut i = 0;
    while i < v.len() {
        // SAFETY: an in-bounds element written with its own value; the
        // volatile write keeps the compiler from dropping it.
        unsafe {
            let p = v.as_mut_ptr().add(i);
            std::ptr::write_volatile(p, std::ptr::read(p));
        }
        i += step;
    }
}

/// Flush denormals to zero for the scope of a process call (x86 SSE).
pub struct DenormalGuard {
    #[cfg(target_arch = "x86_64")]
    old: u32,
}

impl DenormalGuard {
    #[allow(deprecated)]
    #[inline]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
            let old = _mm_getcsr();
            _mm_setcsr(old | 0x8040); // FTZ | DAZ
            DenormalGuard { old }
        }
        #[cfg(not(target_arch = "x86_64"))]
        DenormalGuard {}
    }
}

impl Default for DenormalGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DenormalGuard {
    #[allow(deprecated)]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            std::arch::x86_64::_mm_setcsr(self.old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minor page faults of this thread so far.
    fn faults() -> i64 {
        // SAFETY: getrusage fills the local struct.
        unsafe {
            let mut u: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_THREAD, &mut u);
            u.ru_minflt
        }
    }

    #[test]
    fn a_touched_buffer_takes_no_page_faults_when_written() {
        // 16 MB: the allocator maps it fresh, so an untouched buffer
        // faults once per page (4096 of them) on its first pass.
        const N: usize = 4 << 20;
        let write = |v: &mut [f32]| {
            let f0 = faults();
            for k in (0..v.len()).step_by(256) {
                v[k] = k as f32;
            }
            std::hint::black_box(&v);
            faults() - f0
        };
        let mut lazy = vec![0.0f32; N];
        let lazy_faults = write(&mut lazy);
        let mut t = touched_zeros(N);
        assert!(t.iter().all(|x| *x == 0.0));
        let touched_faults = write(&mut t);
        // (With transparent huge pages always on, the lazy buffer faults
        // only once per 2 MB; the touched one never.)
        assert!(touched_faults < 50, "{touched_faults} (lazy {lazy_faults})");
        assert!(
            touched_faults <= lazy_faults,
            "{touched_faults} {lazy_faults}"
        );
    }

    #[test]
    fn db_conversions() {
        assert!((db_to_gain(6.0206) - 2.0).abs() < 1e-3);
        assert!((gain_to_db(0.5) + 6.0206).abs() < 1e-3);
    }

    #[test]
    fn biquad_shapes_have_the_right_gain() {
        let mut b = Biquad::default();
        b.design(Shape::LowShelf, 48000.0, 100.0, 0.707, 6.0);
        assert!((gain_to_db(b.magnitude(48000.0, 20.0)) - 6.0).abs() < 0.3);
        assert!(gain_to_db(b.magnitude(48000.0, 5000.0)).abs() < 0.1);
        b.design(Shape::Peak, 48000.0, 1000.0, 1.0, -4.0);
        assert!((gain_to_db(b.magnitude(48000.0, 1000.0)) + 4.0).abs() < 0.05);
        b.design(Shape::LowPass, 48000.0, 1000.0, 0.707, 0.0);
        assert!((gain_to_db(b.magnitude(48000.0, 1000.0)) + 3.0).abs() < 0.1);
    }

    #[test]
    fn ramp_ends_exactly() {
        let mut r = Ramp::new(0.0);
        r.set_len(4);
        r.set(1.0);
        let v: Vec<f32> = (0..5).map(|_| r.next()).collect();
        assert_eq!(v[3], 1.0);
        assert_eq!(v[4], 1.0);
        assert!(!r.is_moving());
    }

    #[test]
    fn noise_is_bounded_and_centred() {
        let mut n = Noise::new(7);
        let mut sum = 0.0f64;
        for _ in 0..100_000 {
            let x = n.next();
            assert!((-1.0..=1.0).contains(&x));
            sum += x as f64;
        }
        assert!((sum / 100_000.0).abs() < 0.01);
    }
}
