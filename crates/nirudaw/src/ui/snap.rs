//! 1.6.2 snap: how the Record view snaps (SNAP BAR, SNAP GRID or FREE),
//! the grids (straight, triplet and dotted, 1/1 to 1/64), the ADAPTIVE
//! grid that follows the zoom, and the magnetic points (clip edges,
//! markers, the play position, the loop) a drag catches on.

use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};

/// How positions snap in Record (`UiState::snap`, `UiState::bar`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapMode {
    /// Nothing snaps: exactly where you click.
    Free,
    /// To the grid (fixed or ADAPTIVE).
    #[default]
    Grid,
    /// To the bar lines.
    Bar,
}

impl SnapMode {
    pub const ALL: [SnapMode; 3] = [SnapMode::Grid, SnapMode::Bar, SnapMode::Free];

    pub fn label(self) -> &'static str {
        match self {
            SnapMode::Free => "FREE",
            SnapMode::Grid => "SNAP GRID",
            SnapMode::Bar => "SNAP BAR",
        }
    }

    /// The next mode (click), or the one before (right click).
    pub fn step(self, back: bool) -> SnapMode {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
}

/// The straight grids from a whole note to a 64th (in beats).
pub const STRAIGHT: [f64; 7] = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125, 0.0625];

/// A grid's feel: straight, triplet (2/3) or dotted (3/2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feel {
    Straight,
    Triplet,
    Dotted,
}

impl Feel {
    pub fn factor(self) -> f64 {
        match self {
            Feel::Straight => 1.0,
            Feel::Triplet => 2.0 / 3.0,
            Feel::Dotted => 1.5,
        }
    }

    /// STRAIGHT, TRIPLET, DOTTED and round again.
    pub fn next(self) -> Feel {
        match self {
            Feel::Straight => Feel::Triplet,
            Feel::Triplet => Feel::Dotted,
            Feel::Dotted => Feel::Straight,
        }
    }
}

fn pow2(x: f64) -> bool {
    x >= 0.99 && (x.log2() - x.log2().round()).abs() < 1e-6
}

/// The feel of a grid value.
pub fn feel(g: f64) -> Feel {
    let d = 4.0 / g;
    if pow2(d) {
        Feel::Straight
    } else if pow2(d * 2.0 / 3.0) {
        Feel::Triplet
    } else if pow2(d * 1.5) {
        Feel::Dotted
    } else {
        Feel::Straight
    }
}

/// The straight value a grid is based on (1/8T and 1/8D give 1/8).
pub fn straight(g: f64) -> f64 {
    g / feel(g).factor()
}

/// The grid value with the same base in another feel.
pub fn with_feel(g: f64, f: Feel) -> f64 {
    straight(g) * f.factor()
}

/// "1/16", "1/8T", "1/4D".
pub fn name(g: f64) -> String {
    let d = 4.0 / g;
    if pow2(d) {
        format!("1/{}", d.round() as u32)
    } else if pow2(d * 2.0 / 3.0) {
        format!("1/{}T", (d * 2.0 / 3.0).round() as u32)
    } else if pow2(d * 1.5) {
        format!("1/{}D", (d * 1.5).round() as u32)
    } else {
        format!("{g:.3}")
    }
}

/// A grid one step finer (`d` < 0) or coarser in the same feel, within
/// 1/1 and 1/64.
pub fn step(g: f64, d: i32) -> f64 {
    let f = feel(g);
    let s = straight(g);
    let i = STRAIGHT
        .iter()
        .position(|v| (v - s).abs() < 1e-9)
        .unwrap_or(4) as i32;
    let j = (i - d).clamp(0, STRAIGHT.len() as i32 - 1) as usize;
    STRAIGHT[j] * f.factor()
}

/// The grid of key `1` to `7` (1/1 .. 1/64) in the feel of `g`.
pub fn of_digit(d: u32, g: f64) -> Option<f64> {
    (1..=7)
        .contains(&d)
        .then(|| STRAIGHT[d as usize - 1] * feel(g).factor())
}

/// The smallest distance between grid lines ADAPTIVE allows (pixels).
pub const ADAPT_PX: f32 = 14.0;

/// ADAPTIVE: the finest grid in the feel of `g` whose lines stay at least
/// `ADAPT_PX` apart at `ppb` pixels a beat (a whole note at most).
pub fn adaptive(g: f64, ppb: f32) -> f64 {
    let f = feel(g).factor();
    let mut best = STRAIGHT[0] * f;
    for s in STRAIGHT {
        if (s * f) as f32 * ppb >= ADAPT_PX {
            best = s * f;
        } else {
            break;
        }
    }
    best
}

/// The grid in use: ADAPTIVE from the zoom, else the chosen one.
pub fn active(grid: f64, adapt: bool, ppb: f32) -> f64 {
    if adapt {
        adaptive(grid, ppb)
    } else {
        grid.max(1.0 / 64.0)
    }
}

/// `beat` on the nearest line of `grid`, counted from the bar line
/// before it (so the grid stays on the beat after a meter change).
pub fn to_grid(tm: &TempoMap, beat: f64, grid: f64) -> f64 {
    crate::ui::edit::snap_beat(tm, beat, grid, false)
}

/// `beat` on the nearest bar line.
pub fn to_bar(tm: &TempoMap, beat: f64) -> f64 {
    if tm.free {
        return beat;
    }
    let b = beat.max(0.0);
    let s = tm.bar_start(tm.bar_of(b).0);
    let e = tm.next_bar_line(s + 1e-6);
    if b - s <= e - b {
        s
    } else {
        e
    }
}

/// How close (pixels) a drag must come to a magnetic point to catch it.
pub const MAGNET_PX: f32 = 8.0;

/// The snapped position of `raw`: on the grid or bar by `mode`, unless a
/// magnetic point (beats) is within `MAGNET_PX` and nearer than that
/// line. Returns the beat and the point it caught, if any.
pub fn place(
    tm: &TempoMap,
    raw: f64,
    mode: SnapMode,
    grid: f64,
    ppb: f32,
    magnets: &[f64],
) -> (f64, Option<f64>) {
    let line = match mode {
        SnapMode::Free => return (raw, None),
        SnapMode::Grid => to_grid(tm, raw, grid),
        SnapMode::Bar => to_bar(tm, raw),
    };
    let ppb = ppb.max(1e-3) as f64;
    let near = magnets
        .iter()
        .copied()
        .filter(|m| ((m - raw).abs() * ppb) as f32 <= MAGNET_PX)
        .min_by(|a, b| (a - raw).abs().total_cmp(&(b - raw).abs()));
    match near {
        Some(m) if (m - raw).abs() < (line - raw).abs() - 1e-9 => (m.max(0.0), Some(m)),
        _ => (line.max(0.0), None),
    }
}

// The Record view's zoom and whether Shift inverts the snap, set when an
// event starts, and the magnetic point the last snap caught (for its
// guide line). The UI runs on one thread.
thread_local! {
    static VIEW: std::cell::Cell<(f32, bool)> = const { std::cell::Cell::new((24.0, false)) };
    static GUIDE: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// Set the zoom (pixels a beat) and Shift for the snaps that follow.
pub fn set_view(ppb: f32, invert: bool) {
    VIEW.with(|v| v.set((ppb, invert)));
}

/// The zoom and Shift last set.
pub fn view() -> (f32, bool) {
    VIEW.with(|v| v.get())
}

/// The magnetic point the last snap caught (None: none, or cleared).
pub fn guide() -> Option<f64> {
    GUIDE.with(|g| g.get())
}

pub fn set_guide(at: Option<f64>) {
    GUIDE.with(|g| g.set(at));
}

/// The mode with Shift held: FREE snaps (to the grid, or the bars when
/// those were last chosen), a snap mode goes free.
pub fn inverted(mode: SnapMode, bar: bool) -> SnapMode {
    match mode {
        SnapMode::Free if bar => SnapMode::Bar,
        SnapMode::Free => SnapMode::Grid,
        _ => SnapMode::Free,
    }
}

/// The saved snap settings (ui.json `snap`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub mode: SnapMode,
    #[serde(default = "default_grid")]
    pub grid: f64,
    #[serde(default = "yes")]
    pub adaptive: bool,
    #[serde(default = "yes")]
    pub magnetic: bool,
}

fn default_grid() -> f64 {
    0.25
}

fn yes() -> bool {
    true
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            mode: SnapMode::Grid,
            grid: 0.25,
            adaptive: true,
            magnetic: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Time;

    fn tm() -> TempoMap {
        TempoMap::new(&Time::default(), 48000)
    }

    #[test]
    fn names_and_feels() {
        assert_eq!(name(0.25), "1/16");
        assert_eq!(name(1.0 / 3.0), "1/8T");
        assert_eq!(name(2.0 / 3.0), "1/4T");
        assert_eq!(name(1.5), "1/4D");
        assert_eq!(name(0.375), "1/16D");
        assert_eq!(name(0.0625), "1/64");
        assert_eq!(feel(0.75), Feel::Dotted);
        assert_eq!(with_feel(0.5, Feel::Triplet), 1.0 / 3.0);
        assert_eq!(straight(0.75), 0.5);
        assert_eq!(step(0.25, -1), 0.125);
        assert_eq!(step(0.0625, -1), 0.0625);
        assert_eq!(step(4.0, 1), 4.0);
        assert!((step(1.0 / 3.0, 1) - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(of_digit(5, 1.5), Some(0.25 * 1.5));
        assert_eq!(of_digit(8, 1.0), None);
    }

    #[test]
    fn adaptive_keeps_lines_apart() {
        // 24 px a beat: a 1/8 is 12 px, too close; a 1/4 is 24 px.
        assert_eq!(adaptive(0.25, 24.0), 1.0);
        assert_eq!(adaptive(0.25, 30.0), 0.5);
        assert_eq!(adaptive(0.25, 480.0), 0.0625);
        // Zoomed far out: at most a whole note.
        assert_eq!(adaptive(0.25, 1.5), 4.0);
        // The feel is kept.
        assert!((adaptive(1.0 / 3.0, 24.0) - 2.0 / 3.0).abs() < 1e-12);
        for ppb in [1.5f32, 3.0, 7.0, 24.0, 60.0, 200.0, 480.0] {
            let g = adaptive(0.25, ppb);
            assert!(g as f32 * ppb >= ADAPT_PX || g == 4.0, "{ppb}: {g}");
            assert!(g >= 0.0625);
        }
        assert_eq!(active(0.5, false, 2.0), 0.5);
    }

    #[test]
    fn modes_place_positions() {
        let tm = tm();
        assert_eq!(place(&tm, 5.3, SnapMode::Free, 1.0, 24.0, &[]).0, 5.3);
        assert_eq!(place(&tm, 5.3, SnapMode::Grid, 1.0, 24.0, &[]).0, 5.0);
        assert_eq!(place(&tm, 5.3, SnapMode::Bar, 1.0, 24.0, &[]).0, 4.0);
        assert_eq!(place(&tm, 6.1, SnapMode::Bar, 1.0, 24.0, &[]).0, 8.0);
        // A clip edge 0.2 beats away (4.8 px) wins over the grid line
        // 0.3 beats away.
        let (b, hit) = place(&tm, 5.3, SnapMode::Grid, 1.0, 24.0, &[5.5]);
        assert_eq!((b, hit), (5.5, Some(5.5)));
        // Too far (0.5 beats = 12 px): the grid.
        assert_eq!(place(&tm, 5.0, SnapMode::Grid, 1.0, 24.0, &[5.5]).0, 5.0);
        // Free never catches.
        assert_eq!(place(&tm, 5.3, SnapMode::Free, 1.0, 24.0, &[5.4]).1, None);
    }
}
