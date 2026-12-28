//! The strings each tuning is strung with. A bass tuned down is strung
//! heavier, not just tuned lower: the gauges give each string its tension,
//! its stiffness (inharmonicity) and how slack it is, which sets how far
//! it swings, how much it clanks on the frets and how its pitch sags
//! after a hard attack.
use crate::perform::{Layout, Tuning, MAX_STRINGS};

/// One string as strung on the bass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringSpec {
    /// The open string's MIDI key.
    pub key: u8,
    /// Gauge in inches.
    pub gauge: f32,
    /// Tension in pounds at A4 = 440 Hz.
    pub tension_lb: f32,
    /// The open string's inharmonicity (f_n = n f0 sqrt(1 + B n^2)).
    pub b: f32,
    /// How slack the string is next to a standard E string (1): the
    /// swing for the same pluck, so the fret clank and the pitch sag.
    pub slack: f32,
}

/// Gauges (inches), lowest string first. Long-scale roundwound sets as
/// players string these tunings: a B-standard four-string and an F#
/// bass are heavier than an E five-string.
pub fn gauges(layout: &Layout) -> [f32; MAX_STRINGS] {
    match (layout.tuning, layout.strings >= 5) {
        (Tuning::E, false) => [0.105, 0.085, 0.065, 0.045, 0.0],
        (Tuning::E, true) => [0.130, 0.105, 0.085, 0.065, 0.045],
        (Tuning::B, false) => [0.135, 0.110, 0.085, 0.065, 0.0],
        (Tuning::B, true) => [0.135, 0.110, 0.085, 0.065, 0.050],
        (Tuning::FSharp, false) => [0.180, 0.140, 0.110, 0.085, 0.0],
        (Tuning::FSharp, true) => [0.180, 0.140, 0.110, 0.085, 0.065],
    }
}

pub fn key_hz(key: f32, a4: f32) -> f32 {
    a4 * 2f32.powf((key - 69.0) / 12.0)
}

/// The strings of `layout` on a bass of `scale_in` inches, roundwound or
/// flatwound.
pub fn strings(layout: &Layout, scale_in: f32, flat: bool) -> [StringSpec; MAX_STRINGS] {
    let g = gauges(layout);
    let keys = layout.open_keys();
    let mut out = [StringSpec {
        key: 0,
        gauge: 0.0,
        tension_lb: 0.0,
        b: 0.0,
        slack: 1.0,
    }; MAX_STRINGS];
    for i in 0..MAX_STRINGS {
        let gauge = if g[i] > 0.0 { g[i] } else { 0.045 };
        let f = key_hz(keys[i] as f32, 440.0);
        // Unit weight in lb/in: about 0.16 d^2 for nickel roundwounds
        // (D'Addario's tables), flatwounds are denser.
        let uw = if flat { 0.19 } else { 0.16 } * gauge * gauge;
        let t = uw * (2.0 * scale_in * f).powi(2) / 386.4;
        // Stiffness: fitted to the CC0 DI recordings' open strings (B
        // about 1e-4 on an E string .105, 1.6e-4 on a B .130, near 1e-4
        // on the A and D strings, see NOTES.md), growing with the gauge,
        // falling with the tension and the length. Flatwounds are
        // stiffer.
        let stiff = if gauge > 0.105 { 1.0 } else { 0.3 };
        let b = 1.0e-4
            * (gauge / 0.105).powf(stiff)
            * (36.0 / t)
            * (34.0 / scale_in).powi(2)
            * if flat { 1.4 } else { 1.0 };
        // Slack: the swing for one pluck grows as the tension falls, and
        // a lower string moves slower and further.
        let slack = (36.0 / t) * (41.2 / f).powf(0.7);
        out[i] = StringSpec {
            key: keys[i],
            gauge,
            tension_lb: t,
            b,
            slack,
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lower_tunings_are_heavier_and_slacker() {
        let e = strings(&Layout::new(Tuning::E, 4), 34.0, false);
        let b = strings(&Layout::new(Tuning::B, 4), 34.0, false);
        let fs = strings(&Layout::new(Tuning::FSharp, 4), 34.0, false);
        // A playable tension on every string (25 to 50 lb).
        for s in e
            .iter()
            .take(4)
            .chain(b.iter().take(4))
            .chain(fs.iter().take(4))
        {
            assert!(s.tension_lb > 25.0 && s.tension_lb < 50.0, "{s:?}");
        }
        assert!((e[0].slack - 1.0).abs() < 0.1, "{:?}", e[0]);
        assert!(b[0].slack > 1.2 && fs[0].slack > b[0].slack + 0.2);
        assert!(fs[0].b > b[0].b && b[0].b > e[0].b);
        assert!(fs[0].gauge > b[0].gauge && b[0].gauge > e[0].gauge);
        // Flatwounds: tighter and stiffer.
        let fl = strings(&Layout::new(Tuning::E, 4), 34.0, true);
        assert!(fl[0].tension_lb > e[0].tension_lb && fl[0].b > e[0].b);
    }
}
