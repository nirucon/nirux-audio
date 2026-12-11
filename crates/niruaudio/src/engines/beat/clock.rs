//! The step clock (moved here from NIRUBEAT): turns a stretch of song
//! position into sample-accurate hits, with swing, humanize, probability
//! and ratchets. The caller says what each voice plays on each step, so
//! one clock serves NIRUBEAT's patterns and NIRUDAMB's PULSE (per-voice
//! track lengths, per-step velocity).

/// What a voice plays on one step (`Clock::hits_in` asks the caller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepHit {
    /// 0..1, before the humanize spread.
    pub velocity: f32,
    pub accent: bool,
    /// The chance it plays: 1.0 always.
    pub prob: f32,
    /// 0 one hit, 1 a flam, 2 two hits, 3 three, 4 four even hits.
    pub ratchet: u8,
    /// Echoed in `Hit::step` (the step in the voice's own track).
    pub index: usize,
}

impl Default for StepHit {
    fn default() -> Self {
        StepHit {
            velocity: 1.0,
            accent: false,
            prob: 1.0,
            ratchet: 0,
            index: 0,
        }
    }
}

/// A hit the sequencer asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    /// Sample offset in the block.
    pub offset: usize,
    pub voice: usize,
    pub velocity: f32,
    pub accent: bool,
    /// The step that fired (`StepHit::index`).
    pub step: usize,
}

/// The step grid and the feel.
#[derive(Clone, Copy, Debug)]
pub struct Groove {
    /// The length of a step in quarter notes (0.25 = sixteenths).
    pub step_beats: f64,
    /// 0..1: odd steps move later by up to half a step.
    pub swing: f64,
    /// 0..1: random lateness up to 12 ms and velocity spread.
    pub humanize: f64,
    pub bpm: f64,
    /// Only steps k in this range (one pass of a pattern).
    pub steps: Option<(i64, i64)>,
    /// Added to the step index for the random draws (0 for none).
    pub salt: u64,
}

/// A small integer hash (for probabilities and humanize).
pub fn hash(a: u64, b: u64, c: u64) -> u32 {
    let mut x = a
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(c.wrapping_mul(0x1656_67B1_9E37_79F9));
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    x as u32
}

/// A hash as 0..1.
pub fn unit(h: u32) -> f64 {
    h as f64 / 4_294_967_296.0
}

/// The clock: follows the host position, counts passes (loops).
pub struct Clock {
    /// Bumped when the host position jumps backwards (a loop): new
    /// random draws for probability steps on every pass.
    pub pass: u64,
    last_end: Option<f64>,
    /// Free mode's own position in quarter notes.
    pub free_pos: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    pub fn new() -> Self {
        Clock {
            pass: 0,
            last_end: None,
            free_pos: 0.0,
        }
    }

    /// Forget where the host was (transport stopped).
    pub fn stop(&mut self) {
        self.last_end = None;
    }

    /// Note where the host is: a jump backwards (a loop) starts a new
    /// pass. Returns false when there is nothing to play.
    pub fn advance(&mut self, p0: f64, n: usize, dp: f64) -> bool {
        if let Some(e) = self.last_end {
            if p0 + 1e-9 < e - dp * 0.5 {
                self.pass = self.pass.wrapping_add(1);
            }
        }
        let p1 = p0 + n as f64 * dp;
        self.last_end = Some(p1);
        !(n == 0 || dp <= 0.0 || !p0.is_finite())
    }

    /// Hits with start time in [p0, p0 + n * dp) quarter notes, where `dp`
    /// is quarter notes per sample and `p0` counts from step 0. `step(v,
    /// k)` says what voice `v` plays on absolute step `k` (None: nothing).
    /// Pushes into `out` (fixed capacity, never grows past it).
    #[allow(clippy::too_many_arguments)]
    pub fn hits_in<F: FnMut(usize, i64) -> Option<StepHit>>(
        &self,
        p0: f64,
        n: usize,
        dp: f64,
        g: &Groove,
        voices: usize,
        mut step: F,
        out: &mut [Hit],
        count: &mut usize,
    ) {
        let p1 = p0 + n as f64 * dp;
        let q = g.step_beats;
        if q <= 0.0 || !q.is_finite() {
            return;
        }
        let beats_per_ms = g.bpm / 60_000.0;
        // Hits can sit up to a step plus the humanize delay after their step.
        let late = q + 12.0 * beats_per_ms + 1e-9;
        let mut k0 = ((p0 - late) / q).floor() as i64;
        let mut k1 = (p1 / q).ceil() as i64;
        if let Some((lo, hi)) = g.steps {
            k0 = k0.max(lo);
            k1 = k1.min(hi - 1);
        }
        for k in k0..=k1 {
            let kh = (k as u64).wrapping_add(g.salt);
            let mut base = k as f64 * q;
            if k.rem_euclid(2) == 1 {
                base += g.swing.clamp(0.0, 1.0) * 0.5 * q;
            }
            for v in 0..voices {
                let Some(st) = step(v, k) else {
                    continue;
                };
                let h = hash(kh, v as u64, self.pass);
                if st.prob < 1.0 && unit(h) >= st.prob as f64 {
                    continue;
                }
                let h2 = hash(kh, v as u64 + 100, 7);
                let delay = g.humanize * 12.0 * beats_per_ms * unit(h2);
                let spread = (g.humanize * 0.18 * (unit(hash(h2 as u64, 3, 5)) - 0.5)) as f32;
                let vel = st.velocity + spread;
                // Sub-hits: (offset in quarter notes, velocity factor).
                let mut subs = [(0.0f64, 1.0f32); 4];
                let nsub = match st.ratchet {
                    1 => {
                        // A flam: a soft grace note, the main hit 18 ms later.
                        subs[0] = (0.0, 0.45);
                        subs[1] = (18.0 * beats_per_ms, 1.0);
                        2
                    }
                    2 => {
                        subs[1] = (q * 0.5, 0.8);
                        2
                    }
                    3 => {
                        subs[1] = (q / 3.0, 0.7);
                        subs[2] = (q * 2.0 / 3.0, 0.85);
                        3
                    }
                    4 => {
                        subs[1] = (q * 0.25, 0.7);
                        subs[2] = (q * 0.5, 0.8);
                        subs[3] = (q * 0.75, 0.9);
                        4
                    }
                    _ => 1,
                };
                for &(off, vf) in subs.iter().take(nsub) {
                    let t = base + delay + off;
                    // The first sample at or after t (a tiny tolerance keeps
                    // a hit on a block edge in exactly one block).
                    let i = ((t - p0) / dp - 1e-6).ceil();
                    if i >= 0.0 && i < n as f64 && *count < out.len() {
                        out[*count] = Hit {
                            offset: i as usize,
                            voice: v,
                            velocity: (vel * vf).clamp(0.05, 1.0),
                            accent: st.accent && vf >= 1.0,
                            step: st.index,
                        };
                        *count += 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_lands_on_its_sample() {
        // 120 BPM at 48 kHz: a sixteenth is 6000 samples.
        let dp = 2.0 / 48000.0;
        let g = Groove {
            step_beats: 0.25,
            swing: 0.0,
            humanize: 0.0,
            bpm: 120.0,
            steps: None,
            salt: 0,
        };
        let c = Clock::new();
        let mut out = [Hit::default(); 64];
        let mut n = 0;
        let mut at = Vec::new();
        for b in 0..(48000 / 256) {
            n = 0;
            let p0 = (b * 256) as f64 * dp;
            c.hits_in(
                p0,
                256,
                dp,
                &g,
                2,
                |v, k| {
                    (v == 0).then_some(StepHit {
                        index: k as usize,
                        ..Default::default()
                    })
                },
                &mut out,
                &mut n,
            );
            for h in &out[..n] {
                at.push(b * 256 + h.offset);
            }
        }
        let _ = n;
        assert_eq!(at, (0..8).map(|k| k * 6000).collect::<Vec<_>>());
    }

    #[test]
    fn four_even_ratchets() {
        let dp = 2.0 / 48000.0;
        let g = Groove {
            step_beats: 0.25,
            swing: 0.0,
            humanize: 0.0,
            bpm: 120.0,
            steps: Some((0, 1)),
            salt: 0,
        };
        let mut out = [Hit::default(); 8];
        let mut n = 0;
        Clock::new().hits_in(
            0.0,
            6000,
            dp,
            &g,
            1,
            |_, _| {
                Some(StepHit {
                    ratchet: 4,
                    ..Default::default()
                })
            },
            &mut out,
            &mut n,
        );
        let at: Vec<usize> = out[..n].iter().map(|h| h.offset).collect();
        assert_eq!(at, vec![0, 1500, 3000, 4500]);
    }
}
