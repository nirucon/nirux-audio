//! The hit view: a waveform with hit markers coloured by slot and the
//! threshold line, on the NIRUX LCD glass. The plugin's big display draws
//! with it, and NIRUDAW's TRIGGER dialog does too, so the two look alike.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// The slot colours (mixed a little toward the theme's LCD tone).
const SLOT_RGB: [Rgb; 8] = [
    Rgb(240, 170, 60),
    Rgb(70, 200, 190),
    Rgb(230, 80, 90),
    Rgb(160, 120, 240),
    Rgb(150, 210, 80),
    Rgb(90, 160, 240),
    Rgb(240, 120, 190),
    Rgb(210, 200, 150),
];

/// Slot `i`'s colour.
pub fn slot_color(i: usize, pal: &Palette) -> Rgb {
    SLOT_RGB[i % 8].mix(pal.lcd_on, 0.12)
}

/// The colour of a hit with no slot (unclear under SPLIT).
pub fn none_color(pal: &Palette) -> Rgb {
    pal.lcd_dim.mix(Rgb::WHITE, 0.25)
}

/// The vertical scale (dBFS) of the view.
pub const TOP_DB: f32 = 0.0;
pub const BOTTOM_DB: f32 = -66.0;

/// One marker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// Where, 0..1 across the view.
    pub x: f32,
    /// The slot colour it gets (None: every slot, drawn in the accent;
    /// `unclear` greys it).
    pub class: Option<u8>,
    pub velocity: f32,
    pub unclear: bool,
    /// Drawn larger (the hit under the mouse, a selected hit).
    pub hot: bool,
}

/// What `draw` shows.
#[derive(Clone, Copy, Debug)]
pub struct HitView<'a> {
    /// Peaks (linear, 0..1) per column, left to right.
    pub peaks: &'a [f32],
    /// The adaptive threshold per column (linear), or empty.
    pub thresholds: &'a [f32],
    pub markers: &'a [Marker],
    /// The absolute threshold (dBFS), the draggable line; None hides it.
    pub threshold_db: Option<f32>,
    /// Labels at the bottom left and right ("-4.0 S", "NOW").
    pub left_label: &'a str,
    pub right_label: &'a str,
    /// A line at the top right ("SPLIT 3", "LEARN: SLOT 2").
    pub status: &'a str,
}

/// The plot area inside the glass.
pub fn plot_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 18.0, rect.w - 40.0, rect.h - 34.0)
}

/// The y of a level (dBFS) in the plot.
pub fn y_of_db(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

/// The level (dBFS) at a y in the plot.
pub fn db_of_y(p: &R, y: f32) -> f32 {
    let t = ((p.bottom() - y) / p.h).clamp(0.0, 1.0);
    BOTTOM_DB + t * (TOP_DB - BOTTOM_DB)
}

fn db(x: f32) -> f32 {
    if x > 1e-6 {
        20.0 * x.log10()
    } else {
        -120.0
    }
}

/// The glass, grid and scale (still parts).
pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 5.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 5.0, pal.edge, 0.6, 1.0);
    let p = plot_rect(rect);
    for d in [0.0f32, -12.0, -24.0, -36.0, -48.0, -60.0] {
        let y = y_of_db(&p, d);
        c.line(
            p.x,
            y,
            p.right(),
            y,
            pal.lcd_dim,
            if d == 0.0 { 0.7 } else { 0.3 },
            1.0,
        );
        let t = if d == 0.0 {
            "0".to_string()
        } else {
            format!("{d:.0}")
        };
        c.text(
            Face::Mono,
            7.5,
            p.right() + 4.0,
            y - 5.0,
            Align::Left,
            pal.lcd_on,
            0.5,
            &t,
        );
    }
    for k in 1..8 {
        let x = p.x + p.w * k as f32 / 8.0;
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.18, 1.0);
    }
}

/// The moving parts: the waveform, the threshold, the markers, labels.
pub fn draw(c: &mut Canvas, rect: R, pal: &Palette, v: &HitView) {
    let p = plot_rect(rect);
    let n = v.peaks.len();
    let cap = |s: &str, x: f32, y: f32, al: Align, a: f32, c: &mut Canvas| {
        c.text(Face::Mono, 7.5, x, y, al, pal.lcd_on, a, s);
    };
    if n >= 2 {
        // The waveform: a mirrored envelope on a dB scale, from the
        // middle line out, so quiet bleed still shows.
        let mid = p.y + p.h * 0.5;
        let half = p.h * 0.5;
        let h_of = |x: f32| -> f32 {
            let t = ((db(x) - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
            half * t
        };
        let xs = |i: usize| p.x + p.w * i as f32 / (n - 1) as f32;
        let mut top = Vec::with_capacity(n * 2 + 2);
        for (i, pk) in v.peaks.iter().enumerate() {
            top.push((xs(i), mid - h_of(*pk)));
        }
        let mut poly = top.clone();
        for (i, pk) in v.peaks.iter().enumerate().rev() {
            poly.push((xs(i), mid + h_of(*pk)));
        }
        let tone = pal.lcd_on.mix(Rgb::WHITE, 0.5);
        c.polygon(&poly, tone, 0.22);
        c.polyline(&top, tone, 0.55, 1.0);
        let bottom: Vec<(f32, f32)> = v
            .peaks
            .iter()
            .enumerate()
            .map(|(i, pk)| (xs(i), mid + h_of(*pk)))
            .collect();
        c.polyline(&bottom, tone, 0.55, 1.0);
        // The adaptive threshold, faint, mirrored.
        if v.thresholds.len() == n {
            let warn = pal.warn.mix(Rgb::WHITE, 0.2);
            let up: Vec<(f32, f32)> = v
                .thresholds
                .iter()
                .enumerate()
                .map(|(i, t)| (xs(i), mid - h_of(*t)))
                .collect();
            c.polyline(&up, warn, 0.35, 1.0);
        }
        // The absolute threshold: the draggable line (both halves).
        if let Some(t) = v.threshold_db {
            let warn = pal.warn.mix(Rgb::WHITE, 0.15);
            let hh = h_of(10f32.powf(t / 20.0));
            for y in [mid - hh, mid + hh] {
                c.line(p.x, y, p.right(), y, warn, 0.9, 1.4);
            }
            cap(
                &format!("THRESHOLD {t:.0} DB"),
                p.x + 4.0,
                mid - hh - 11.0,
                Align::Left,
                0.85,
                c,
            );
        }
    }
    // Markers.
    for m in v.markers {
        if !(0.0..=1.0).contains(&m.x) {
            continue;
        }
        let x = p.x + p.w * m.x;
        let col = if m.unclear {
            none_color(pal)
        } else {
            match m.class {
                Some(k) => slot_color(k as usize, pal),
                None => pal.accent,
            }
        };
        let hgt = p.h * (0.25 + 0.75 * m.velocity.clamp(0.0, 1.0));
        let y0 = p.y + p.h * 0.5 - hgt * 0.5;
        c.line(
            x,
            y0,
            x,
            y0 + hgt,
            col,
            if m.unclear { 0.6 } else { 0.95 },
            if m.hot { 2.6 } else { 1.6 },
        );
        let r = if m.hot { 5.0 } else { 3.4 };
        c.circle(x, p.y + 4.0, r, col, 1.0);
        if m.hot {
            c.ring(x, p.y + 4.0, r + 2.5, col, 0.8, 1.2);
        }
    }
    cap(v.left_label, p.x, p.bottom() + 5.0, Align::Left, 0.55, c);
    cap(
        v.right_label,
        p.right(),
        p.bottom() + 5.0,
        Align::Right,
        0.55,
        c,
    );
    cap(
        v.status,
        rect.right() - 8.0,
        rect.y + 5.0,
        Align::Right,
        0.9,
        c,
    );
}

/// The marker nearest `x` (logical, in `rect`) within `slack` pixels.
pub fn marker_at(rect: R, markers: &[Marker], x: f32, slack: f32) -> Option<usize> {
    let p = plot_rect(rect);
    markers
        .iter()
        .enumerate()
        .map(|(i, m)| (i, (p.x + p.w * m.x - x).abs()))
        .filter(|(_, d)| *d <= slack)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Whether `y` is on the threshold line (either half) at `threshold_db`.
pub fn on_threshold(rect: R, threshold_db: f32, y: f32, slack: f32) -> bool {
    let p = plot_rect(rect);
    let mid = p.y + p.h * 0.5;
    let t = ((threshold_db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    let hh = p.h * 0.5 * t;
    (y - (mid - hh)).abs() <= slack || (y - (mid + hh)).abs() <= slack
}

/// The threshold (dBFS) a drag to `y` sets.
pub fn threshold_at(rect: R, y: f32) -> f32 {
    let p = plot_rect(rect);
    let mid = p.y + p.h * 0.5;
    let t = ((y - mid).abs() / (p.h * 0.5)).clamp(0.0, 1.0);
    (BOTTOM_DB + t * (TOP_DB - BOTTOM_DB)).clamp(-80.0, 0.0)
}
