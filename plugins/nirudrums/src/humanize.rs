//! The drummer: how a written hit is played. NIRUDRUMS reports a fixed
//! look-ahead latency (25 ms) that the host compensates, so a hit can be
//! placed both earlier and later than the note in the MIDI item.
//!
//! The model, all scaled by Humanize (and Timing or Velocity):
//! - a per-piece feel from the drummer style (snare behind, hats pushing,
//!   kick on the grid) plus the Feel switch (ahead, on, behind);
//! - a slow, correlated drift of the time feel, a smooth function of the
//!   song position (two octaves of value noise over 4 and 16 beats), so
//!   the band breathes rather than jitters, and the same song position
//!   always plays the same way (Take picks another performance);
//! - loud hits a little later than soft ones (a bigger stroke);
//! - small per-hit jitter, also a function of the song position;
//! - accents by position in the bar (downbeats up, off-sixteenths down);
//! - fatigue: long fast runs on one piece lose level and drag a little;
//! - hand alternation for fast repeats: the weaker hand a bit softer and
//!   later;
//! - hits on two pieces at the same moment are spread like a real flam;
//! - velocity jitter.
use crate::kit::*;
use crate::params::PIECES;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Mean offset per piece, ms (positive: behind the beat).
    pub feel: [f32; PIECES],
    /// Random timing, ms (one standard deviation).
    pub jitter: f32,
    /// The drift's size, ms.
    pub drift: f32,
    /// Velocity jitter (fraction).
    pub vel: f32,
    /// Accent depth (fraction at a downbeat).
    pub accent: f32,
    /// Backbeat lift (snare on 2 and 4).
    pub backbeat: f32,
    /// Fatigue rate.
    pub fatigue: f32,
    /// The flam spread of simultaneous hits, ms.
    pub flam: f32,
    /// How much later a loud hit lands, ms.
    pub vel_timing: f32,
    /// The weak hand: level loss (fraction) and lag (ms).
    pub hand: f32,
    pub hand_lag: f32,
}

const fn feel(
    kick: f32,
    snare: f32,
    toms: f32,
    hat: f32,
    ride: f32,
    cym: f32,
    perc: f32,
) -> [f32; PIECES] {
    [
        kick, snare, toms, toms, toms, toms, hat, ride, cym, cym, cym, cym, perc,
    ]
}

/// The drummer styles (the order of `params::DRUMMERS`).
pub static PROFILES: [Profile; 6] = [
    // Tight Studio: a session player with a click.
    Profile {
        feel: feel(0.0, 1.0, 0.5, -1.0, -0.5, 1.0, 0.0),
        jitter: 1.2,
        drift: 1.5,
        vel: 0.05,
        accent: 0.06,
        backbeat: 0.03,
        fatigue: 0.3,
        flam: 2.0,
        vel_timing: 1.0,
        hand: 0.04,
        hand_lag: 0.6,
    },
    // Live Doom: heavy, behind, big swings of dynamics, slow breath.
    Profile {
        feel: feel(2.0, 6.0, 5.0, 2.0, 3.0, 7.0, 3.0),
        jitter: 3.0,
        drift: 4.5,
        vel: 0.08,
        accent: 0.14,
        backbeat: 0.06,
        fatigue: 0.4,
        flam: 5.0,
        vel_timing: 3.0,
        hand: 0.07,
        hand_lag: 1.5,
    },
    // Laid-back Goth: the snare lags, hats even, cold and steady.
    Profile {
        feel: feel(0.5, 8.0, 3.0, 1.0, 2.0, 3.0, 2.0),
        jitter: 1.8,
        drift: 2.5,
        vel: 0.05,
        accent: 0.08,
        backbeat: 0.05,
        fatigue: 0.3,
        flam: 3.0,
        vel_timing: 1.5,
        hand: 0.05,
        hand_lag: 0.8,
    },
    // Driving Rock: hats and kick push, a fat backbeat.
    Profile {
        feel: feel(-1.5, 2.0, 0.0, -4.0, -3.0, 0.5, -1.0),
        jitter: 2.0,
        drift: 3.0,
        vel: 0.07,
        accent: 0.12,
        backbeat: 0.1,
        fatigue: 0.5,
        flam: 3.0,
        vel_timing: 1.5,
        hand: 0.06,
        hand_lag: 1.0,
    },
    // Sloppy Punk: rushing, loose, tiring fast.
    Profile {
        feel: feel(-3.0, -2.0, -2.0, -5.0, -4.0, -1.0, -3.0),
        jitter: 5.5,
        drift: 6.0,
        vel: 0.14,
        accent: 0.1,
        backbeat: 0.04,
        fatigue: 1.0,
        flam: 7.0,
        vel_timing: 2.5,
        hand: 0.12,
        hand_lag: 2.5,
    },
    // Ritual: toms and floor lead, deep accents, wide flams.
    Profile {
        feel: feel(1.0, 3.0, 2.0, 2.0, 2.0, 4.0, 1.0),
        jitter: 3.5,
        drift: 5.0,
        vel: 0.11,
        accent: 0.2,
        backbeat: 0.0,
        fatigue: 0.6,
        flam: 6.0,
        vel_timing: 2.5,
        hand: 0.08,
        hand_lag: 1.5,
    },
];

/// The settings of one block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// 0..1.
    pub amount: f32,
    /// 0..2.
    pub timing: f32,
    pub velocity: f32,
    pub accent: f32,
    pub drift: f32,
    /// -1 ahead, 0 on, 1 behind.
    pub feel: f32,
    pub profile: usize,
    pub take: u32,
    /// The look-ahead in ms (0: hits can only come late).
    pub ahead_ms: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            amount: 0.0,
            timing: 1.0,
            velocity: 1.0,
            accent: 1.0,
            drift: 1.0,
            feel: 0.0,
            profile: 0,
            take: 0,
            ahead_ms: 25.0,
        }
    }
}

/// A written hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Seconds since the instance started (for fatigue and hands).
    pub time: f64,
    /// Song position in quarter notes, when the host says.
    pub beats: Option<f64>,
    pub piece: usize,
    pub art: u8,
    pub vel: f32,
}

/// How it is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    /// Offset from the written time, ms (negative: early).
    pub ms: f32,
    pub vel: f32,
    /// 0 the leading hand, 1 the other.
    pub hand: u8,
}

fn hash(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^ (x >> 33)
}

/// -1..1 from a hash.
fn unit(h: u64) -> f32 {
    (h >> 11) as f32 / (1u64 << 53) as f32 * 2.0 - 1.0
}

/// A roughly normal value from a hash (sum of three uniforms).
fn normal(h: u64) -> f32 {
    (unit(hash(h ^ 1)) + unit(hash(h ^ 2)) + unit(hash(h ^ 3))) * 0.577
}

/// Smooth value noise over `x` with knots at integers: -1..1, C1.
fn value_noise(x: f64, seed: u64) -> f32 {
    let i = x.floor();
    let t = (x - i) as f32;
    let a = unit(hash(
        seed ^ (i as i64 as u64).wrapping_mul(0x9e3779b97f4a7c15),
    ));
    let b = unit(hash(
        seed ^ ((i as i64 + 1) as u64).wrapping_mul(0x9e3779b97f4a7c15),
    ));
    let s = t * t * (3.0 - 2.0 * t);
    a + (b - a) * s
}

/// The drift at a song position: two octaves, ms per unit of `size`.
pub fn drift_at(beats: f64, seed: u64) -> f32 {
    1.05 * value_noise(beats / 16.0, seed ^ 0xd1f7) + 0.65 * value_noise(beats / 4.0, seed ^ 0x77aa)
}

/// The accent of a position in a 4/4 bar: (downbeat, beat, eighth, sixteenth).
fn accent_of(beats: f64) -> (f32, bool) {
    let in_bar = beats.rem_euclid(4.0);
    let frac = in_bar.fract();
    let near = |x: f64| (x - x.round()).abs() < 0.03;
    let a = if in_bar < 0.03 || in_bar > 3.97 {
        1.0
    } else if near(frac) || frac > 0.97 {
        0.45
    } else if (frac - 0.5).abs() < 0.03 {
        -0.1
    } else {
        -0.6
    };
    let backbeat = (in_bar - 1.0).abs() < 0.03 || (in_bar - 3.0).abs() < 0.03;
    (a, backbeat)
}

#[derive(Clone, Debug)]
pub struct Human {
    last: [f64; PIECES],
    fatigue: [f32; PIECES],
    hand: [u8; PIECES],
    /// Recent hits for flams: (written time, piece).
    recent: [(f64, usize); 8],
    n_recent: usize,
    counter: u64,
}

impl Default for Human {
    fn default() -> Self {
        Human {
            last: [-1e9; PIECES],
            fatigue: [0.0; PIECES],
            hand: [0; PIECES],
            recent: [(-1e9, 0); 8],
            n_recent: 0,
            counter: 0,
        }
    }
}

impl Human {
    pub fn reset(&mut self) {
        *self = Human::default();
    }

    pub fn fatigue(&self, p: usize) -> f32 {
        self.fatigue[p]
    }

    /// Play a written hit.
    pub fn play(&mut self, h: &Hit, s: &Settings) -> Played {
        let p = h.piece.min(PIECES - 1);
        let prof = &PROFILES[s.profile.min(PROFILES.len() - 1)];
        let amt = s.amount.clamp(0.0, 1.0);
        let seed = hash(s.take as u64 + 1);
        self.counter = self.counter.wrapping_add(1);
        // The hit's identity: its song position (repeatable) or a counter.
        let ident = match h.beats {
            Some(b) => hash(seed ^ ((b * 960.0).round() as i64 as u64) ^ ((p as u64) << 56)),
            None => hash(seed ^ self.counter.wrapping_mul(0x9e37_79b9) ^ ((p as u64) << 56)),
        };
        // Fatigue and hands follow the real gaps between hits.
        let ioi = (h.time - self.last[p]).max(0.0) as f32;
        self.last[p] = h.time;
        let fast = ioi < 0.16;
        if fast {
            self.fatigue[p] =
                (self.fatigue[p] + prof.fatigue * 0.025 * (0.16 - ioi) / 0.16 * 4.0).min(1.0);
        } else {
            self.fatigue[p] *= (-(ioi - 0.16) / 0.6).exp();
        }
        let f = self.fatigue[p];
        let hand = if ioi < 0.25 && !matches!(p, P_KICK) {
            self.hand[p] ^= 1;
            self.hand[p]
        } else {
            self.hand[p] = 0;
            0
        };
        if amt <= 0.0 {
            self.remember(h.time, p);
            return Played {
                ms: 0.0,
                vel: h.vel,
                hand,
            };
        }
        // Timing.
        let beat_pos = h.beats.unwrap_or(h.time * 2.0);
        let mut ms = prof.feel[p] + s.feel * 6.0;
        ms += s.drift * prof.drift * drift_at(beat_pos, seed);
        ms += prof.vel_timing * (h.vel - 0.6);
        ms += prof.jitter * (1.0 + 1.5 * f) * normal(ident);
        ms += 3.0 * f * prof.fatigue;
        if hand == 1 {
            ms += prof.hand_lag;
        }
        // Simultaneous hits on other pieces: spread like hands and feet do.
        if let Some(n) = self.simultaneous(h.time, p) {
            let side = unit(hash(ident ^ 0xf1a));
            ms += prof.flam * (0.35 + 0.65 * side.abs()) * if n % 2 == 0 { 1.0 } else { -0.6 };
        }
        ms *= amt * s.timing;
        // Velocity.
        let mut v = h.vel;
        if let Some(b) = h.beats {
            let (a, back) = accent_of(b);
            let mut acc = prof.accent * a;
            if back && p == P_SNARE {
                acc += prof.backbeat;
            }
            v *= 1.0 + amt * s.accent * acc;
        }
        v *= 1.0 + amt * s.velocity * prof.vel * normal(ident ^ 0x5e1);
        v *= 1.0 - amt * 0.22 * f;
        if hand == 1 {
            v *= 1.0 - amt * prof.hand;
        }
        let v = v.clamp(0.02, 1.0);
        self.remember(h.time, p);
        let lo = if s.ahead_ms > 0.0 {
            -(s.ahead_ms - 0.5)
        } else {
            0.0
        };
        let hi = 25.0f32.max(s.ahead_ms);
        Played {
            ms: ms.clamp(lo, hi),
            vel: v,
            hand,
        }
    }

    fn simultaneous(&self, t: f64, p: usize) -> Option<usize> {
        let n = self
            .recent
            .iter()
            .take(self.n_recent)
            .filter(|(rt, rp)| (t - rt).abs() < 0.0015 && *rp != p)
            .count();
        (n > 0).then_some(n)
    }

    fn remember(&mut self, t: f64, p: usize) {
        self.recent.rotate_right(1);
        self.recent[0] = (t, p);
        self.n_recent = (self.n_recent + 1).min(self.recent.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(feel: f32, profile: usize, piece: usize, amount: f32) -> Vec<f32> {
        let mut h = Human::default();
        let s = Settings {
            amount,
            feel,
            profile,
            ..Default::default()
        };
        (0..2000)
            .map(|k| {
                let b = k as f64 * 0.5;
                h.play(
                    &Hit {
                        time: b * 0.5,
                        beats: Some(b),
                        piece,
                        art: SNARE,
                        vel: 0.7,
                    },
                    &s,
                )
                .ms
            })
            .collect()
    }

    fn mean(v: &[f32]) -> f32 {
        v.iter().sum::<f32>() / v.len() as f32
    }

    #[test]
    fn feel_moves_the_mean_and_stays_bounded() {
        let ahead = mean(&run(-1.0, 0, P_SNARE, 1.0));
        let on = mean(&run(0.0, 0, P_SNARE, 1.0));
        let behind = mean(&run(1.0, 0, P_SNARE, 1.0));
        assert!(
            ahead < on - 3.0 && on < behind - 3.0,
            "{ahead} {on} {behind}"
        );
        // The snare of the laid-back drummer lags the kick.
        let snare = mean(&run(0.0, 2, P_SNARE, 1.0));
        let kick = mean(&run(0.0, 2, P_KICK, 1.0));
        assert!(snare > kick + 4.0, "{snare} {kick}");
        for p in 0..PROFILES.len() {
            for v in run(1.0, p, P_SNARE, 1.0) {
                assert!((-24.5..=25.0).contains(&v), "{v}");
            }
        }
        assert!(run(1.0, 4, P_SNARE, 0.0).iter().all(|&v| v == 0.0));
    }

    #[test]
    fn drift_is_correlated() {
        // Neighbouring hits share most of the drift: the lag-1
        // autocorrelation of the offsets is high, unlike white jitter.
        let v = run(0.0, 1, P_KICK, 1.0);
        let m = mean(&v);
        let d: Vec<f32> = v.iter().map(|x| x - m).collect();
        let var: f32 = d.iter().map(|x| x * x).sum();
        let lag1: f32 = d.windows(2).map(|w| w[0] * w[1]).sum();
        let lag64: f32 = d.windows(65).map(|w| w[0] * w[64]).sum();
        assert!(lag1 / var > 0.5, "lag1 {}", lag1 / var);
        assert!(lag64 / var < lag1 / var - 0.2, "lag64 {}", lag64 / var);
    }
}
