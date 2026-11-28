//! What the correction does with a detected pitch, once per analysis hop:
//! choose the target note (with hysteresis), split the pitch into its
//! vibrato and the rest, pull the rest toward the target at the retune
//! speed (slower on long notes with Humanize), leave notes inside the
//! tolerance and fast glides (speech) alone, and take away as much
//! vibrato as asked. Hard style snaps the period itself to the target.
use crate::params::{HARD, NATURAL, TIGHT};
use crate::scales;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub style: usize,
    /// Allowed pitch classes.
    pub mask: u16,
    /// 0..1.
    pub amount: f32,
    pub speed_ms: f32,
    pub humanize: f32,
    /// Vibrato kept, 0..1.
    pub vibrato: f32,
    pub tolerance_cents: f32,
    pub glide: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: NATURAL,
            mask: 0xfff,
            amount: 1.0,
            speed_ms: 60.0,
            humanize: 0.0,
            vibrato: 1.0,
            tolerance_cents: 0.0,
            glide: 0.0,
        }
    }
}

pub struct Corrector {
    dt: f32,
    lp: Lp2,
    pending: f32,
    in_note: bool,
    gap: f32,
    reference: f32,
    pub target: f32,
    age: f32,
    s: f32,
    avg: f32,
    prev_nv: f32,
    slope: f32,
    /// The shift to apply now (semitones).
    pub shift: f32,
    /// Detected pitch (MIDI) without its vibrato, 0 when unvoiced.
    pub pitch: f32,
    /// The raw detected pitch (MIDI), 0 when unvoiced.
    pub raw: f32,
    /// Hard style: lock the period to this many Hz (0: no lock).
    pub lock_hz: f32,
    pub lock_amount: f32,
}

impl Corrector {
    /// `hop_s`: seconds between updates.
    pub fn new(hop_s: f32) -> Self {
        let lp = Lp2::new(1.0 / hop_s, 2.2);
        Corrector {
            dt: hop_s,
            lp,
            pending: 0.0,
            in_note: false,
            gap: 1.0,
            reference: 0.0,
            target: 0.0,
            age: 0.0,
            s: 0.0,
            avg: 0.0,
            prev_nv: 0.0,
            slope: 0.0,
            shift: 0.0,
            pitch: 0.0,
            raw: 0.0,
            lock_hz: 0.0,
            lock_amount: 0.0,
        }
    }

    pub fn reset(&mut self) {
        let dt = self.dt;
        *self = Corrector::new(dt);
    }

    fn start_note(&mut self, p: f32, mask: u16) {
        self.in_note = true;
        self.reference = p;
        self.lp.reset();
        self.pending = 0.0;
        self.target = scales::nearest(p, mask);
        self.age = 0.0;
        self.avg = p;
        self.prev_nv = p;
        self.slope = 0.0;
    }

    /// One hop: `midi` is the detected pitch (None when unvoiced).
    pub fn update(&mut self, midi: Option<f32>, st: &Settings) {
        let dt = self.dt;
        let k = |ms: f32| {
            if ms <= 0.0 {
                1.0
            } else {
                1.0 - (-dt * 1000.0 / ms).exp()
            }
        };
        let Some(p) = midi else {
            self.gap += dt;
            // Keep the note through short consonants.
            if self.gap > 0.08 {
                self.in_note = false;
            }
            self.s += k(15.0) * (0.0 - self.s);
            self.shift = self.s;
            self.pitch = 0.0;
            self.raw = 0.0;
            self.lock_hz = 0.0;
            return;
        };
        self.gap = 0.0;
        if !self.in_note || (p - self.reference).abs() > 7.0 {
            self.start_note(p, st.mask);
            if st.style == HARD {
                self.s = 0.0;
            }
        }
        self.age += dt;
        self.raw = p;
        // The target, with hysteresis and a moment's patience so that
        // vibrato near the middle of two notes does not flip it.
        let cand = scales::nearest(p, st.mask);
        let (hyst, patience) = match st.style {
            HARD => (0.06, 0.0),
            TIGHT => (0.16, 0.035),
            _ => (0.3, 0.06),
        };
        if cand != self.target && (p - cand).abs() + hyst < (p - self.target).abs() {
            self.pending += dt;
        } else {
            self.pending = 0.0;
        }
        if self.pending > patience {
            // A new note (legato): its pitch is measured afresh.
            self.target = cand;
            self.pending = 0.0;
            self.age = 0.0;
            self.reference = p;
            self.lp.reset();
            self.avg = p;
            self.prev_nv = p;
        } else if scales::nearest(self.target, st.mask) != self.target {
            // The scale changed under the note.
            self.target = cand;
        }
        // The pitch without its vibrato (a 2.2 Hz low-pass from the note's
        // start) and the vibrato itself.
        let nv = self.reference + self.lp.tick(p - self.reference);
        let vib = p - nv;
        self.pitch = nv;
        // Glide speed (semitones per second) of the pitch without vibrato.
        let sl = (nv - self.prev_nv) / dt;
        self.prev_nv = nv;
        self.slope += k(30.0) * (sl.abs() - self.slope);
        self.avg += k(150.0) * (nv - self.avg);
        if st.style == HARD {
            self.s = st.amount * (self.target - p);
            self.shift = self.s;
            self.lock_hz = scales::midi_to_hz(self.target);
            self.lock_amount = st.amount;
            return;
        }
        self.lock_hz = 0.0;
        let (speed, hum) = if st.style == TIGHT {
            (st.speed_ms * 0.4, st.humanize * 0.5)
        } else {
            (st.speed_ms, st.humanize)
        };
        // Tolerance: a note whose average is close enough is left alone.
        let err_avg = (self.target - self.avg).abs() * 100.0;
        let tol = st.tolerance_cents;
        let gate = if tol <= 0.0 {
            1.0
        } else {
            ((err_avg - tol) / 6.0).clamp(0.0, 1.0)
        };
        // Glides (speech, slides) are left alone as far as asked.
        let gl = ((self.slope - 3.0) / 6.0).clamp(0.0, 1.0);
        let glide_w = if st.style == NATURAL {
            1.0 - st.glide * gl
        } else {
            1.0 - 0.5 * st.glide * gl
        };
        let want = st.amount * gate * glide_w * (self.target - nv);
        // Humanize: sustained notes are pulled more and more slowly, so
        // their drift stays while their average is still corrected.
        let sustain = ((self.age - 0.15) / 0.5).clamp(0.0, 1.0);
        let tau = speed * (1.0 + 4.0 * hum * sustain);
        self.s += k(tau) * (want - self.s);
        self.shift = self.s - (1.0 - st.vibrato) * vib;
    }
}

/// A second-order Butterworth low-pass for slow control signals (the kit's
/// biquad keeps its corner above 5 Hz).
#[derive(Clone, Copy, Debug)]
struct Lp2 {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Lp2 {
    fn new(rate: f32, fc: f32) -> Self {
        let w = std::f64::consts::TAU * fc as f64 / rate as f64;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b1 = (1.0 - c) / a0;
        Lp2 {
            b: [(b1 * 0.5) as f32, b1 as f32, (b1 * 0.5) as f32],
            a: [(-2.0 * c / a0) as f32, ((1.0 - alpha) / a0) as f32],
            z: [0.0; 2],
        }
    }

    fn reset(&mut self) {
        self.z = [0.0; 2];
    }

    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
