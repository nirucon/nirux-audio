//! CPU cost checks for tests that must hold on a busy machine.
//!
//! A cost test measures thread CPU time (waiting for a core is not
//! counted) and divides by how much slower a fixed reference workload runs
//! right now than on an idle development machine. Other work on the
//! machine (parallel builds, a shared CI runner, a sibling hyperthread,
//! clocks held down) slows the reference as much as the plugin, so the
//! budget follows the machine; a plugin that got slower by itself still
//! fails, because the reference did not change.

/// CPU time of the calling thread in seconds.
pub fn thread_cpu() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes one timespec we own.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } == 0;
    if ok {
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    } else {
        // No thread clock: wall time since the first call.
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
    }
}

/// The reference workload's CPU time on an idle machine, in seconds
/// (0.121 to 0.124 on an Intel Xeon W-1250 desktop, release build; about
/// the speed of the laptop i7-1165G7 the plugin budgets are set on).
pub const REFERENCE_SECS: f64 = 0.125;

/// The most a busy machine may widen a budget.
pub const MAX_SLOWDOWN: f64 = 3.0;

/// A fixed DSP-like workload: a biquad cascade and a little table work
/// over float samples. Returns its thread CPU time in seconds.
pub fn reference_secs() -> f64 {
    use std::hint::black_box;
    let t = thread_cpu();
    let mut s = [[0.0f32; 4]; 4];
    let c = black_box([0.2f32, 0.4, 0.2, -0.6, 0.25]);
    let mut table = [0.0f32; 1024];
    let mut acc = 0.0f32;
    let mut x = 0.5f32;
    for i in 0..REFERENCE_SAMPLES {
        x = black_box(x * 0.999 + 0.001 * ((i & 255) as f32));
        let mut y = x;
        for st in s.iter_mut() {
            let o = c[0] * y + c[1] * st[0] + c[2] * st[1] - c[3] * st[2] - c[4] * st[3];
            st[1] = st[0];
            st[0] = y;
            st[3] = st[2];
            st[2] = o;
            y = o;
        }
        let k = (i * 7) & 1023;
        table[k] = 0.5 * table[k] + y;
        acc += table[(k + 512) & 1023];
    }
    black_box(acc);
    thread_cpu() - t
}

const REFERENCE_SAMPLES: usize = 16_000_000;

/// How much slower this machine runs the reference now than idle: 1 or
/// more, at most `MAX_SLOWDOWN`. Measure it right next to the work.
pub fn slowdown() -> f64 {
    (reference_secs() / REFERENCE_SECS).clamp(1.0, MAX_SLOWDOWN)
}
