//! The spaces: delay lengths, diffusion, early reflections and damping
//! that give each mode its character. Times are milliseconds at Size 50 %.

/// Early reflection taps per channel (the most any space uses).
pub const MAX_TAPS: usize = 16;
/// The size scale at Size 0 % and 100 % (50 % is 1.0).
pub const SCALE_MIN: f32 = 0.45;
pub const SCALE_MAX: f32 = 1.55;

pub fn size_scale(size_percent: f32) -> f32 {
    SCALE_MIN + (SCALE_MAX - SCALE_MIN) * (size_percent / 100.0).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub name: &'static str,
    /// Shortest and longest of the 16 tank lines.
    pub line_ms: (f32, f32),
    /// The allpass inside each tank line, and its gain.
    pub ap_ms: (f32, f32),
    pub ap_gain: f32,
    /// The input diffusers (in series) and their gain.
    pub diff_ms: [f32; 4],
    pub diff_gain: f32,
    /// Early reflections: tap count, first and last tap, the level fall
    /// over that span (dB), how uneven the taps are (0..1), clustering
    /// (rocky walls), their colour, and a seed.
    pub er_taps: usize,
    pub er_ms: (f32, f32),
    pub er_fall_db: f32,
    pub er_rough: f32,
    pub er_clusters: usize,
    pub er_lp_hz: f32,
    pub er_seed: u32,
    /// Crossovers of the three decay bands.
    pub low_hz: f32,
    pub high_hz: f32,
    /// Delay modulation at 100 %: depth and base rate.
    pub mod_ms: f32,
    pub mod_hz: f32,
    /// Level trim of the late tail and the early reflections (dB).
    pub late_db: f32,
    pub early_db: f32,
}

pub static TABLE: [Space; 7] = [
    Space {
        name: "Room",
        line_ms: (7.0, 23.0),
        ap_ms: (1.1, 3.3),
        ap_gain: 0.5,
        diff_ms: [0.8, 1.3, 2.1, 3.0],
        diff_gain: 0.62,
        er_taps: 10,
        er_ms: (1.6, 22.0),
        er_fall_db: 9.0,
        er_rough: 0.35,
        er_clusters: 0,
        er_lp_hz: 9000.0,
        er_seed: 11,
        low_hz: 220.0,
        high_hz: 6000.0,
        mod_ms: 0.25,
        mod_hz: 1.0,
        late_db: -2.0,
        early_db: 0.0,
    },
    Space {
        name: "Chamber",
        line_ms: (13.0, 41.0),
        ap_ms: (1.7, 5.1),
        ap_gain: 0.55,
        diff_ms: [1.1, 1.9, 2.9, 4.4],
        diff_gain: 0.66,
        er_taps: 12,
        er_ms: (3.0, 40.0),
        er_fall_db: 10.0,
        er_rough: 0.3,
        er_clusters: 0,
        er_lp_hz: 8000.0,
        er_seed: 23,
        low_hz: 220.0,
        high_hz: 5000.0,
        mod_ms: 0.35,
        mod_hz: 0.8,
        late_db: 0.0,
        early_db: -1.0,
    },
    Space {
        name: "Plate",
        line_ms: (9.0, 31.0),
        ap_ms: (2.0, 6.0),
        ap_gain: 0.62,
        diff_ms: [0.6, 1.0, 1.7, 2.7],
        diff_gain: 0.75,
        er_taps: 6,
        er_ms: (0.4, 6.0),
        er_fall_db: 6.0,
        er_rough: 0.2,
        er_clusters: 0,
        er_lp_hz: 12000.0,
        er_seed: 37,
        low_hz: 300.0,
        high_hz: 9000.0,
        mod_ms: 0.5,
        mod_hz: 0.7,
        late_db: -1.0,
        early_db: -6.0,
    },
    Space {
        name: "Hall",
        line_ms: (32.0, 97.0),
        ap_ms: (3.0, 9.0),
        ap_gain: 0.55,
        diff_ms: [1.5, 2.5, 3.9, 5.8],
        diff_gain: 0.68,
        er_taps: 12,
        er_ms: (7.0, 85.0),
        er_fall_db: 10.0,
        er_rough: 0.3,
        er_clusters: 0,
        er_lp_hz: 6500.0,
        er_seed: 41,
        low_hz: 200.0,
        high_hz: 4500.0,
        mod_ms: 0.6,
        mod_hz: 0.5,
        late_db: 4.0,
        early_db: -1.5,
    },
    Space {
        name: "Cathedral",
        line_ms: (58.0, 181.0),
        ap_ms: (5.0, 14.0),
        ap_gain: 0.58,
        diff_ms: [2.3, 3.8, 5.9, 8.9],
        diff_gain: 0.7,
        er_taps: 14,
        er_ms: (16.0, 170.0),
        er_fall_db: 9.0,
        er_rough: 0.3,
        er_clusters: 0,
        er_lp_hz: 5000.0,
        er_seed: 53,
        low_hz: 180.0,
        high_hz: 3600.0,
        mod_ms: 0.9,
        mod_hz: 0.35,
        late_db: 8.0,
        early_db: -2.0,
    },
    Space {
        name: "Cave",
        line_ms: (27.0, 131.0),
        ap_ms: (2.4, 11.0),
        ap_gain: 0.45,
        diff_ms: [1.2, 2.7, 4.3, 7.1],
        diff_gain: 0.55,
        er_taps: 16,
        er_ms: (4.0, 210.0),
        er_fall_db: 8.0,
        er_rough: 0.8,
        er_clusters: 4,
        er_lp_hz: 3200.0,
        er_seed: 67,
        low_hz: 160.0,
        high_hz: 2400.0,
        mod_ms: 0.5,
        mod_hz: 0.4,
        late_db: 6.0,
        early_db: 0.0,
    },
    Space {
        name: "Abyss",
        line_ms: (89.0, 307.0),
        ap_ms: (7.0, 22.0),
        ap_gain: 0.6,
        diff_ms: [3.1, 5.3, 8.2, 12.7],
        diff_gain: 0.72,
        er_taps: 8,
        er_ms: (55.0, 420.0),
        er_fall_db: 12.0,
        er_rough: 0.5,
        er_clusters: 0,
        er_lp_hz: 2600.0,
        er_seed: 79,
        low_hz: 140.0,
        high_hz: 2800.0,
        mod_ms: 1.4,
        mod_hz: 0.22,
        late_db: 11.0,
        early_db: -3.0,
    },
];

/// Where each of the 16 lines sits between the shortest and the longest
/// (log spaced, interleaved so that neighbours in the mixing matrix differ,
/// with small offsets so no two ratios are simple).
pub const LINE_SPREAD: [f32; 16] = [
    0.000, 0.531, 0.268, 0.803, 0.127, 0.662, 0.405, 0.938, 0.071, 0.597, 0.334, 0.871, 0.199,
    0.734, 0.466, 1.000,
];
/// The same for the allpasses inside the lines (a different order).
pub const AP_SPREAD: [f32; 16] = [
    0.62, 0.11, 0.87, 0.36, 0.03, 0.74, 0.49, 0.95, 0.24, 0.57, 0.81, 0.17, 0.43, 0.68, 0.30, 0.99,
];

pub fn spread(range: (f32, f32), u: f32) -> f32 {
    range.0 * (range.1 / range.0).powf(u)
}

/// One channel's early reflections: (time ms at scale 1, gain).
#[derive(Clone, Copy, Debug, Default)]
pub struct Taps {
    pub n: usize,
    pub ms: [f32; MAX_TAPS],
    pub gain: [f32; MAX_TAPS],
}

fn rng(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// The early reflections of `space` for channel `ch` (0 or 1), with unit
/// energy.
pub fn taps(space: &Space, ch: usize) -> Taps {
    let mut t = Taps {
        n: space.er_taps.min(MAX_TAPS),
        ..Default::default()
    };
    let mut seed = space
        .er_seed
        .wrapping_mul(2654435761)
        .wrapping_add(ch as u32 * 977 + 1);
    for _ in 0..4 {
        rng(&mut seed);
    }
    let (a, b) = space.er_ms;
    let clusters = space.er_clusters;
    for k in 0..t.n {
        let u = if clusters > 0 {
            // Rocky walls: reflections bunch up around a few surfaces.
            let per = t.n.div_ceil(clusters);
            let c = k / per;
            let centre = (c as f32 + 0.35 + 0.3 * rng(&mut seed)) / clusters as f32;
            (centre + 0.06 * (rng(&mut seed) - 0.5)).clamp(0.0, 1.0)
        } else {
            ((k as f32 + 0.25 + 0.5 * rng(&mut seed)) / t.n as f32).clamp(0.0, 1.0)
        };
        // Denser early on, as in a real room.
        let shaped = u.powf(1.4);
        t.ms[k] = a + (b - a) * shaped;
        let level = 10f32.powf(-space.er_fall_db * shaped / 20.0);
        let rough = 1.0 - space.er_rough * rng(&mut seed);
        let sign = if rng(&mut seed) < 0.5 { -1.0 } else { 1.0 };
        t.gain[k] = sign * level * rough;
    }
    let e: f32 = t.gain[..t.n].iter().map(|g| g * g).sum();
    if e > 0.0 {
        let k = 1.0 / e.sqrt();
        for g in &mut t.gain[..t.n] {
            *g *= k;
        }
    }
    t
}

/// The longest early reflection of any space at scale 1 (ms).
pub fn longest_tap_ms() -> f32 {
    TABLE.iter().map(|s| s.er_ms.1).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_are_inside_their_span_and_normalised() {
        for s in &TABLE {
            for ch in 0..2 {
                let t = taps(s, ch);
                let e: f32 = t.gain[..t.n].iter().map(|g| g * g).sum();
                assert!((e - 1.0).abs() < 1e-3, "{}", s.name);
                for &m in &t.ms[..t.n] {
                    assert!(m >= s.er_ms.0 - 1e-3 && m <= s.er_ms.1 + 1e-3);
                }
            }
            assert_ne!(taps(s, 0).ms, taps(s, 1).ms, "{}: stereo", s.name);
        }
    }
}
