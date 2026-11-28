//! The display: on the left the transfer curve of the circuit at the
//! current drive and character, with the live input peak marked on it; on
//! the right the input spectrum (grey) and the output spectrum (lit), from
//! rings the audio thread fills. The glass, grids and scales are drawn once
//! (`background`); `draw` draws the curves and the read-outs.
use crate::circuits;
use crate::engine::scope;
use crate::params::*;
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::cell::RefCell;

pub const SCREEN: u32 = 0;
pub const RECT: R = R::new(16.0, 62.0, 624.0, 170.0);

/// The input range the transfer curve shows (-12 dBFS either side).
const XR: f32 = 0.25;
const TOP_DB: f32 = 0.0;
const BOTTOM_DB: f32 = -96.0;
const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;
/// Points of the spectrum curves.
const POINTS: usize = 120;

/// The transfer pane (square) inside the display at `rect`.
pub fn transfer_rect(rect: R) -> R {
    let s = rect.h - 38.0;
    R::new(rect.x + 10.0, rect.y + 22.0, s, s)
}

/// The spectrum pane.
pub fn spectrum_rect(rect: R) -> R {
    let t = transfer_rect(rect);
    let x = t.right() + 22.0;
    R::new(x, t.y, rect.right() - 34.0 - x, t.h)
}

/// How much the transfer pane's input axis is stretched near zero.
const STRETCH: f32 = 4.0;

/// The input level at a point -1..1 of the transfer pane's axis.
fn from_axis(a: f32) -> f32 {
    XR * (STRETCH * a).sinh() / STRETCH.sinh()
}

/// The axis point -1..1 of an input level.
fn to_axis(x: f32) -> f32 {
    (x / XR * STRETCH.sinh()).asinh() / STRETCH
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / F_LO).ln() / (F_HI / F_LO).ln()).clamp(0.0, 1.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

/// Changes when a new block arrives or a setting the display shows moves.
pub fn look(shared: &Shared) -> u64 {
    let mut h = slot(shared, scope::FRAME).to_bits() as u64;
    for (k, p) in [MODE, DRIVE, CHARACTER, AUTO_LEVEL, GATE, QUALITY]
        .iter()
        .enumerate()
    {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(7 * k as u32 + 5);
    }
    h
}

/// The still part: glass, grids and scales.
pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    // Transfer: axes, a quarter grid and the clean (unity) diagonal.
    let t = transfer_rect(rect);
    c.rrect_stroke(t, 2.0, pal.lcd_dim, 0.5, 1.0);
    for k in 1..4 {
        let a = if k == 2 { 0.6 } else { 0.25 };
        let x = t.x + t.w * k as f32 / 4.0;
        let y = t.y + t.h * k as f32 / 4.0;
        c.line(x, t.y, x, t.bottom(), pal.lcd_dim, a, 1.0);
        c.line(t.x, y, t.right(), y, pal.lcd_dim, a, 1.0);
    }
    // Ticks at -40, -20 dBFS and the edges (-12 dBFS) on the stretched axis.
    for db in [-40.0f32, -20.0] {
        for sgn in [-1.0f32, 1.0] {
            let x = t.cx() + sgn * t.w * 0.5 * to_axis(niruaudio::dsp::db_to_gain(db));
            c.line(x, t.bottom() - 4.0, x, t.bottom(), pal.lcd_dim, 0.8, 1.0);
        }
    }
    caption(c, t.x, t.bottom() + 4.0, Align::Left, pal, 0.55, "-0.25");
    caption(
        c,
        t.right(),
        t.bottom() + 4.0,
        Align::Right,
        pal,
        0.55,
        "+0.25 FS",
    );
    // Spectrum: decades and 24 dB lines.
    let p = spectrum_rect(rect);
    for db in [0.0f32, -24.0, -48.0, -72.0, -96.0] {
        let y = dy(&p, db);
        c.line(p.x, y, p.right(), y, pal.lcd_dim, 0.3, 1.0);
        let label = if db == 0.0 {
            "0".to_string()
        } else {
            format!("{db:.0}")
        };
        caption(c, p.right() + 4.0, y - 5.0, Align::Left, pal, 0.55, &label);
    }
    for (f, label) in [
        (50.0, ""),
        (100.0, "100"),
        (200.0, ""),
        (500.0, ""),
        (1000.0, "1K"),
        (2000.0, ""),
        (5000.0, ""),
        (10000.0, "10K"),
    ] {
        let x = fx(&p, f);
        let a = if label.is_empty() { 0.18 } else { 0.4 };
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, a, 1.0);
        if !label.is_empty() {
            caption(c, x, p.bottom() + 4.0, Align::Center, pal, 0.55, label);
        }
    }
    caption(c, p.x, p.bottom() + 4.0, Align::Left, pal, 0.55, "20");
    caption(
        c,
        p.right(),
        p.bottom() + 4.0,
        Align::Right,
        pal,
        0.55,
        "20K",
    );
}

/// The analyser's work buffers, kept per editor thread.
struct Analyser {
    fft: Fft,
    window: Vec<f32>,
    buf: Vec<Complex>,
    mags: Vec<f32>,
}

thread_local! {
    static ANALYSER: RefCell<Option<Analyser>> = const { RefCell::new(None) };
}

/// The spectrum of ring `base` as `POINTS` dB values on the log axis.
fn spectrum(shared: &Shared, base: usize, out: &mut [f32; POINTS]) {
    let n = scope::RING;
    let sr = shared.sample_rate.get().max(8000.0);
    let pos = slot(shared, scope::WPOS) as usize % n;
    ANALYSER.with(|a| {
        let mut a = a.borrow_mut();
        let an = a.get_or_insert_with(|| Analyser {
            fft: Fft::new(n),
            window: hann(n),
            buf: vec![Complex::ZERO; n],
            mags: vec![0.0; n / 2],
        });
        let norm = 2.0 / an.window.iter().sum::<f32>();
        for i in 0..n {
            let v = slot(shared, base + (pos + i) % n);
            an.buf[i] = Complex::new(v * an.window[i], 0.0);
        }
        an.fft.forward(&mut an.buf);
        for k in 0..n / 2 {
            an.mags[k] = an.buf[k].norm_sqr();
        }
        let bin = sr / n as f32;
        let ratio = (F_HI / F_LO).powf(1.0 / (POINTS - 1) as f32);
        for (j, o) in out.iter_mut().enumerate() {
            let f = F_LO * ratio.powi(j as i32);
            // The strongest bin in this point's share of the axis.
            let lo = ((f / ratio.sqrt()) / bin).floor().max(1.0) as usize;
            let hi = (((f * ratio.sqrt()) / bin).ceil() as usize).clamp(lo + 1, n / 2);
            let m = an.mags[lo.min(n / 2 - 1)..hi]
                .iter()
                .fold(0.0f32, |m, v| m.max(*v));
            *o = 10.0 * (m.max(1e-20)).log10() + 20.0 * norm.log10();
        }
    });
}

/// The moving part.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let mode = (shared.get(MODE) as usize).min(MODES.len() - 1);
    let drive = shared.get(DRIVE);
    let ch = shared.get(CHARACTER) * 0.01;
    let g = db_to_gain(circuits::gain_db(mode, drive));

    // The transfer curve, scaled to fit the pane. The input axis is
    // stretched near zero (asinh), so the knee shows even at high gain.
    let t = transfer_rect(rect);
    let n = 97;
    let ys: Vec<f32> = (0..n)
        .map(|i| from_axis(2.0 * i as f32 / (n - 1) as f32 - 1.0))
        .map(|x| circuits::curve(mode, g, ch, x))
        .collect();
    let peak_y = ys.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let sy = 0.92 / peak_y;
    let px = |i: usize| t.x + t.w * i as f32 / (n - 1) as f32;
    let py = |y: f32| t.cy() - y * sy * t.h * 0.5;
    let pts: Vec<(f32, f32)> = ys
        .iter()
        .enumerate()
        .map(|(i, &y)| (px(i), py(y)))
        .collect();
    // The level the signal reaches now: a band over the used part of the curve.
    let peak = slot(shared, scope::PEAK);
    let reach = to_axis(peak.min(XR));
    if reach > 0.002 {
        let w = t.w * 0.5 * reach;
        c.rect(
            R::new(t.cx() - w, t.y + 1.0, 2.0 * w, t.h - 2.0),
            pal.accent,
            0.12,
        );
    }
    c.polyline(&pts, pal.accent, 1.0, 1.8);
    if reach > 0.002 {
        let y = circuits::curve(mode, g, ch, peak.min(XR));
        let mx = t.cx() + t.w * 0.5 * reach;
        c.circle(mx, py(y), 3.0, pal.lcd_on, 0.95);
        if peak > XR {
            caption(
                c,
                t.right() - 4.0,
                t.bottom() - 14.0,
                Align::Right,
                pal,
                0.85,
                "OVER",
            );
        }
    }

    // The spectra.
    let p = spectrum_rect(rect);
    let mut sin = [0.0f32; POINTS];
    let mut sout = [0.0f32; POINTS];
    spectrum(shared, scope::IN, &mut sin);
    spectrum(shared, scope::OUT, &mut sout);
    let ratio = (F_HI / F_LO).powf(1.0 / (POINTS - 1) as f32);
    let xs: Vec<f32> = (0..POINTS)
        .map(|j| fx(&p, F_LO * ratio.powi(j as i32)))
        .collect();
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.6);
    let mut area = Vec::with_capacity(POINTS + 2);
    area.push((p.x, p.bottom()));
    area.extend(xs.iter().zip(sin.iter()).map(|(&x, &d)| (x, dy(&p, d))));
    area.push((p.right(), p.bottom()));
    c.polygon(&area, tone, 0.14);
    c.polyline(&area[1..=POINTS], tone, 0.4, 1.0);
    let line: Vec<(f32, f32)> = xs
        .iter()
        .zip(sout.iter())
        .map(|(&x, &d)| (x, dy(&p, d)))
        .collect();
    c.polyline(&line, pal.accent, 1.0, 1.5);

    // Read-outs.
    let top = rect.y + 6.0;
    let cname = circuits::CHARACTER_NAMES[mode];
    caption(
        c,
        rect.x + 10.0,
        top,
        Align::Left,
        pal,
        0.9,
        &format!(
            "{}   {} {:.0} %",
            MODES[mode].to_uppercase(),
            cname,
            ch * 100.0
        ),
    );
    let mut parts: Vec<String> = Vec::new();
    if shared.get(GATE) > PARAMS[GATE].min + 0.01 {
        parts.push(if slot(shared, scope::GATE) >= 0.5 {
            "GATE OPEN".into()
        } else {
            "GATE SHUT".into()
        });
    }
    if shared.get(AUTO_LEVEL) >= 0.5 {
        let a = slot(shared, scope::AUTO_DB);
        let a = if a.abs() < 0.05 { 0.0 } else { a };
        parts.push(format!("AUTO {a:+.1} DB"));
    }
    let f = slot(shared, scope::FACTOR) as usize;
    let f = if f == 0 {
        Q_FACTOR[(shared.get(QUALITY) as usize).min(2)]
    } else {
        f
    };
    parts.push(format!("{f}X"));
    caption(
        c,
        rect.right() - 10.0,
        top,
        Align::Right,
        pal,
        0.9,
        &parts.join("   "),
    );
    let mut lx = p.x;
    for (name, col) in [("IN", tone), ("OUT", pal.accent)] {
        c.rect(R::new(lx, top + 14.0, 10.0, 2.5), col, 0.95);
        caption(c, lx + 14.0, top + 11.0, Align::Left, pal, 0.85, name);
        lx += 24.0 + 7.0 * name.len() as f32;
    }
}

/// Hover help for a spot in the display (`x`, `y` relative to `rect`).
pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (ax, ay) = (rect.x + x, rect.y + y);
    let mode = (shared.get(MODE) as usize).min(MODES.len() - 1);
    let t = transfer_rect(rect);
    let p = spectrum_rect(rect);
    let line = if ay < t.y {
        if ax < rect.cx() {
            circuits::CHARACTER_HELP[mode]
        } else {
            "Auto level gain, gate and oversampling"
        }
    } else if t.grow(4.0).contains(ax, ay) {
        "Transfer curve; dot: input peak now"
    } else if p.grow(4.0).contains(ax, ay) {
        "Spectrum: input grey, output lit"
    } else {
        circuits::MODE_HELP[mode]
    };
    Some(line.to_string())
}
