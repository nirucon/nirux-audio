//! The media a loop can wear out on, and the map of its flaking.
//!
//! Each character says how a loop on that medium sounds when it is fully
//! worn (decay 1); the engine walks from clean to that with curves of
//! its own. The flaking is a fixed map per capture: places along the loop
//! where the oxide lets go, each with the decay at which it starts, how
//! wide it grows and how deep. Because the map belongs to the loop, the
//! same spots wear on every pass and grow as the loop decays, and the
//! decay can be scrubbed back and forth (the map is a pure function of
//! the seed, the decay and the amount).
use niruaudio::music::unit;

pub const CHARACTER_NAMES: &[&str] = &["Ferric Loop", "Worn Cassette", "Wax Acetate", "Steel Wire"];

/// A medium at full wear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Character {
    /// The highest frequency left (Hz) and the low cut (Hz).
    pub high: f32,
    pub high_q: f32,
    pub low: f32,
    /// A resonance the medium leaves (Hz, dB, Q): a head bump, a horn.
    pub peak_hz: f32,
    pub peak_db: f32,
    pub peak_q: f32,
    /// Wow (ms, Hz), flutter (ms, Hz) and slow drift (ms).
    pub wow_ms: f32,
    pub wow_hz: f32,
    pub flutter_ms: f32,
    pub flutter_hz: f32,
    pub drift_ms: f32,
    /// The pitch sinks this many cents over one pass.
    pub sag_cents: f32,
    /// Saturation drive (0..1.5) and its asymmetry (even harmonics).
    pub drive: f32,
    pub asym: f32,
    /// The noise floor against the loop's own level (dB), its top (Hz),
    /// and crackles per second.
    pub hiss_db: f32,
    pub hiss_top: f32,
    pub crackle: f32,
    /// Flakes on the loop, their widest (ms), and the fast crumbling of
    /// the oxide around them (0..1).
    pub flakes: f32,
    pub flake_ms: f32,
    pub crumble: f32,
    /// Level lost (dB).
    pub loss_db: f32,
    /// How far the stereo falls to one channel (0..1), and the head's
    /// azimuth error (ms between the channels).
    pub collapse: f32,
    pub azimuth_ms: f32,
    /// Print-through: a copy of the loop this many seconds away (negative:
    /// a pre-echo) at this level (dB).
    pub print_s: f32,
    pub print_db: f32,
    /// What is left smears into a ghost (0..1 of a short diffuser).
    pub smear: f32,
}

pub const CHARACTERS: [Character; 4] = [
    // Ferric Loop: a quarter-inch splice loop around a capstan. Highs go
    // first, a warm head bump stays, slow wow, the layers print through
    // as a pre-echo.
    Character {
        high: 2300.0,
        high_q: 0.62,
        low: 55.0,
        peak_hz: 95.0,
        peak_db: 2.5,
        peak_q: 0.8,
        wow_ms: 1.7,
        wow_hz: 0.43,
        flutter_ms: 0.10,
        flutter_hz: 7.3,
        drift_ms: 1.1,
        sag_cents: 38.0,
        drive: 0.65,
        asym: 0.28,
        hiss_db: -21.0,
        hiss_top: 9000.0,
        crackle: 0.0,
        flakes: 18.0,
        flake_ms: 70.0,
        crumble: 0.5,
        loss_db: 15.0,
        collapse: 0.55,
        azimuth_ms: 0.12,
        print_s: -0.8,
        print_db: -29.0,
        smear: 0.35,
    },
    // Worn Cassette: narrow and dull, fast flutter, many short crinkles,
    // hiss up front, the image folds to the middle, a post-echo.
    Character {
        high: 1700.0,
        high_q: 0.72,
        low: 110.0,
        peak_hz: 220.0,
        peak_db: 1.5,
        peak_q: 0.7,
        wow_ms: 0.9,
        wow_hz: 1.1,
        flutter_ms: 0.32,
        flutter_hz: 10.7,
        drift_ms: 0.6,
        sag_cents: 22.0,
        drive: 0.8,
        asym: 0.12,
        hiss_db: -15.0,
        hiss_top: 12000.0,
        crackle: 0.0,
        flakes: 30.0,
        flake_ms: 28.0,
        crumble: 0.8,
        loss_db: 13.0,
        collapse: 0.85,
        azimuth_ms: 0.25,
        print_s: 1.2,
        print_db: -33.0,
        smear: 0.25,
    },
    // Wax Acetate: a cut lacquer played to death. A horn in the mids, no
    // lows, surface noise and crackle, an eccentric slow wobble, long
    // skips, mono.
    Character {
        high: 3200.0,
        high_q: 1.1,
        low: 300.0,
        peak_hz: 1500.0,
        peak_db: 6.0,
        peak_q: 0.9,
        wow_ms: 2.4,
        wow_hz: 0.55,
        flutter_ms: 0.05,
        flutter_hz: 5.0,
        drift_ms: 0.3,
        sag_cents: 12.0,
        drive: 0.5,
        asym: 0.04,
        hiss_db: -25.0,
        hiss_top: 4200.0,
        crackle: 14.0,
        flakes: 8.0,
        flake_ms: 160.0,
        crumble: 0.3,
        loss_db: 16.0,
        collapse: 1.0,
        azimuth_ms: 0.0,
        print_s: 0.0,
        print_db: -120.0,
        smear: 0.5,
    },
    // Steel Wire: a wire spool, thin and hard. A bright honk, fast
    // flutter and a twist in the level, buzzing noise, tiny kinks, the
    // pitch stretching down, strong print-through from the wound layers.
    Character {
        high: 4200.0,
        high_q: 0.9,
        low: 400.0,
        peak_hz: 2400.0,
        peak_db: 5.0,
        peak_q: 1.2,
        wow_ms: 0.7,
        wow_hz: 0.8,
        flutter_ms: 0.5,
        flutter_hz: 15.5,
        drift_ms: 1.4,
        sag_cents: 55.0,
        drive: 1.2,
        asym: 0.0,
        hiss_db: -14.0,
        hiss_top: 6000.0,
        crackle: 2.0,
        flakes: 40.0,
        flake_ms: 9.0,
        crumble: 1.0,
        loss_db: 14.0,
        collapse: 0.7,
        azimuth_ms: 0.3,
        print_s: -0.35,
        print_db: -31.0,
        smear: 0.2,
    },
];

impl Character {
    /// A blend of two media (a character change glides).
    pub fn lerp(a: &Character, b: &Character, t: f32) -> Character {
        let m = |x: f32, y: f32| x + (y - x) * t;
        // Frequencies glide on a log scale.
        let g = |x: f32, y: f32| x * (y / x).powf(t);
        Character {
            high: g(a.high, b.high),
            high_q: m(a.high_q, b.high_q),
            low: g(a.low, b.low),
            peak_hz: g(a.peak_hz, b.peak_hz),
            peak_db: m(a.peak_db, b.peak_db),
            peak_q: m(a.peak_q, b.peak_q),
            wow_ms: m(a.wow_ms, b.wow_ms),
            wow_hz: m(a.wow_hz, b.wow_hz),
            flutter_ms: m(a.flutter_ms, b.flutter_ms),
            flutter_hz: m(a.flutter_hz, b.flutter_hz),
            drift_ms: m(a.drift_ms, b.drift_ms),
            sag_cents: m(a.sag_cents, b.sag_cents),
            drive: m(a.drive, b.drive),
            asym: m(a.asym, b.asym),
            hiss_db: m(a.hiss_db, b.hiss_db),
            hiss_top: g(a.hiss_top, b.hiss_top),
            crackle: m(a.crackle, b.crackle),
            flakes: m(a.flakes, b.flakes),
            flake_ms: m(a.flake_ms, b.flake_ms),
            crumble: m(a.crumble, b.crumble),
            loss_db: m(a.loss_db, b.loss_db),
            collapse: m(a.collapse, b.collapse),
            azimuth_ms: m(a.azimuth_ms, b.azimuth_ms),
            print_s: if t < 0.5 { a.print_s } else { b.print_s },
            print_db: m(a.print_db, b.print_db),
            smear: m(a.smear, b.smear),
        }
    }
}

/// The most flakes a loop has.
pub const MAX_FLAKES: usize = 48;

/// One flake at a decay: where (0..1 of the loop), how wide (0..1 of the
/// loop) and how deep (0..1, 1 a full gap).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flake {
    pub at: f32,
    pub width: f32,
    pub depth: f32,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The flakes of a loop `len_s` seconds long with this seed, at decay
/// `decay` (0..1) and flaking `amount` (0..2): writes the ones that show
/// into `out` and returns how many. A pure function, so the editor draws
/// exactly what the engine plays.
pub fn flakes(
    c: &Character,
    seed: u32,
    len_s: f32,
    decay: f32,
    amount: f32,
    out: &mut [Flake; MAX_FLAKES],
) -> usize {
    if amount <= 0.0 || decay <= 0.0 || len_s <= 0.0 {
        return 0;
    }
    // More flakes on a longer loop (the count is per 8 s), never more
    // than the table holds.
    let count = ((c.flakes * (len_s / 8.0).clamp(0.25, 3.0)).round() as usize).clamp(1, MAX_FLAKES);
    let mut n = 0;
    for i in 0..count {
        let k = i as u64 * 4;
        // Some spots go early, most late: thresholds lean toward the end.
        let start = 0.06 + 0.86 * unit(seed, k + 1).powf(0.75);
        let q = (decay - start) / (1.0 - start).max(0.05);
        if q <= 0.0 {
            continue;
        }
        let grow = (smooth(q) * amount).min(1.6);
        let ms = c.flake_ms * (0.3 + 1.4 * unit(seed, k + 2));
        let width = (ms * 0.001 * grow / len_s).min(0.2);
        let depth = ((0.45 + 0.55 * unit(seed, k + 3)) * (grow * 1.4).min(1.0)).min(1.0);
        out[n] = Flake {
            at: unit(seed, k),
            width,
            depth,
        };
        n += 1;
    }
    n
}

/// The level a flake map leaves at loop position `x` (0..1): flat inside
/// a flake, with soft edges of `edge` (0..1 of the loop) so a gap never
/// clicks.
pub fn flake_gain(map: &[Flake], x: f32, edge: f32) -> f32 {
    let mut g = 1.0f32;
    for f in map {
        let mut d = (x - f.at).abs();
        if d > 0.5 {
            d = 1.0 - d;
        }
        let half = 0.5 * f.width;
        if d >= half + edge {
            continue;
        }
        let w = if d <= half {
            1.0
        } else {
            let t = (d - half) / edge.max(1e-9);
            0.5 + 0.5 * (std::f32::consts::PI * t).cos()
        };
        g *= 1.0 - f.depth * w;
    }
    g.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flakes_grow_with_the_decay_and_stay_in_place() {
        let c = &CHARACTERS[0];
        let mut a = [Flake::default(); MAX_FLAKES];
        let mut b = [Flake::default(); MAX_FLAKES];
        assert_eq!(flakes(c, 7, 4.0, 0.0, 1.0, &mut a), 0);
        let na = flakes(c, 7, 4.0, 0.5, 1.0, &mut a);
        let nb = flakes(c, 7, 4.0, 0.9, 1.0, &mut b);
        assert!(nb >= na && nb > 0, "{na} {nb}");
        // Every flake at 0.5 is still there at 0.9, at least as wide.
        for f in &a[..na] {
            let g = b[..nb].iter().find(|g| g.at == f.at).expect("same spot");
            assert!(g.width >= f.width && g.depth >= f.depth);
        }
        // Gains are in 0..1 and the map is smooth at the edges.
        let edge = 0.004 / 4.0;
        let mut prev = flake_gain(&b[..nb], 0.0, edge);
        for i in 1..40000 {
            let g = flake_gain(&b[..nb], i as f32 / 40000.0, edge);
            assert!((0.0..=1.0).contains(&g));
            assert!((g - prev).abs() < 0.05, "step {} at {i}", g - prev);
            prev = g;
        }
    }

    #[test]
    fn characters_blend_continuously() {
        let a = &CHARACTERS[0];
        let b = &CHARACTERS[3];
        assert_eq!(Character::lerp(a, b, 0.0), *a);
        let m = Character::lerp(a, b, 0.5);
        assert!(m.high > a.high.min(b.high) && m.high < a.high.max(b.high));
    }
}
