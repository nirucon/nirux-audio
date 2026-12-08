//! The displays: a spectrum of the output (mono sum, 4096 point FFT,
//! log frequency), a vectorscope with the correlation, and the loudness
//! read-outs (momentary, short-term, integrated, true peak).
use crate::engine::scope;
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use std::cell::RefCell;

pub const SPECTRUM: u32 = 0;
pub const VECTOR: u32 = 1;
pub const LOUDNESS: u32 = 2;

const SPEC_TOP: f32 = 0.0;
const SPEC_BOTTOM: f32 = -96.0;
const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

fn glass(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
}

fn spec_plot(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 18.0, rect.w - 40.0, rect.h - 36.0)
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / F_LO).ln() / (F_HI / F_LO).ln()).clamp(0.0, 1.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - SPEC_BOTTOM) / (SPEC_TOP - SPEC_BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

/// The parts that never move.
pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
    match id {
        SPECTRUM => {
            let p = spec_plot(rect);
            for db in [0.0f32, -24.0, -48.0, -72.0] {
                let y = dy(&p, db);
                c.line(p.x, y, p.right(), y, pal.lcd_dim, 0.4, 1.0);
                caption(
                    c,
                    p.right() + 4.0,
                    y - 5.0,
                    Align::Left,
                    pal,
                    0.55,
                    &format!("{db:.0}"),
                );
            }
            for (f, t) in [
                (50.0, "50"),
                (100.0, "100"),
                (200.0, "200"),
                (500.0, "500"),
                (1000.0, "1K"),
                (2000.0, "2K"),
                (5000.0, "5K"),
                (10000.0, "10K"),
            ] {
                let x = fx(&p, f);
                c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.25, 1.0);
                caption(c, x, p.bottom() + 5.0, Align::Center, pal, 0.55, t);
            }
            caption(c, p.x, rect.y + 6.0, Align::Left, pal, 0.8, "SPECTRUM");
        }
        VECTOR => {
            let (cx, cy, rad) = vec_geom(rect);
            c.line(
                cx - rad,
                cy + rad,
                cx + rad,
                cy - rad,
                pal.lcd_dim,
                0.3,
                1.0,
            );
            c.line(
                cx - rad,
                cy - rad,
                cx + rad,
                cy + rad,
                pal.lcd_dim,
                0.3,
                1.0,
            );
            c.line(cx, cy - rad, cx, cy + rad, pal.lcd_dim, 0.45, 1.0);
            caption(
                c,
                rect.x + 8.0,
                rect.y + 6.0,
                Align::Left,
                pal,
                0.8,
                "VECTOR",
            );
            caption(c, cx - rad, cy - rad - 2.0, Align::Center, pal, 0.55, "L");
            caption(c, cx + rad, cy - rad - 2.0, Align::Center, pal, 0.55, "R");
            let b = corr_bar(rect);
            c.rrect_stroke(b, 2.0, pal.lcd_dim, 0.5, 1.0);
            caption(c, b.x, b.bottom() + 3.0, Align::Left, pal, 0.55, "-1");
            caption(c, b.cx(), b.bottom() + 3.0, Align::Center, pal, 0.55, "0");
            caption(
                c,
                b.right(),
                b.bottom() + 3.0,
                Align::Right,
                pal,
                0.55,
                "+1",
            );
        }
        _ => {
            caption(
                c,
                rect.x + 8.0,
                rect.y + 6.0,
                Align::Left,
                pal,
                0.8,
                "LOUDNESS",
            );
        }
    }
}

fn vec_geom(rect: R) -> (f32, f32, f32) {
    let rad = ((rect.w - 24.0).min(rect.h - 58.0) * 0.5).max(10.0);
    (rect.cx(), rect.y + 22.0 + rad, rad)
}

fn corr_bar(rect: R) -> R {
    R::new(rect.x + 14.0, rect.bottom() - 26.0, rect.w - 28.0, 8.0)
}

/// Redraw whenever new audio arrived.
pub fn look(shared: &Shared) -> u64 {
    (slot(shared, scope::POS).to_bits() as u64)
        ^ (slot(shared, scope::INTEGRATED).to_bits() as u64) << 32
}

/// The FFT, its window and its buffer, made on the first frame drawn.
type Analyser = Option<(Fft, Vec<f32>, Vec<Complex>)>;

thread_local! {
    static FFT: RefCell<Analyser> = const { RefCell::new(None) };
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        SPECTRUM => draw_spectrum(c, rect, shared, pal),
        VECTOR => draw_vector(c, rect, shared, pal),
        _ => draw_loudness(c, rect, shared, pal),
    }
}

fn draw_spectrum(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let n = scope::SPEC_LEN;
    let pos = slot(shared, scope::POS) as usize % n;
    let sr = shared_rate(shared);
    let p = spec_plot(rect);
    let pts = FFT.with(|cell| {
        let mut cell = cell.borrow_mut();
        let (fft, win, buf) = cell.get_or_insert_with(|| {
            (
                Fft::new(n),
                niruaudio::dsp::fft::hann(n),
                vec![Complex::new(0.0, 0.0); n],
            )
        });
        for (k, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(slot(shared, scope::SPEC + (pos + k) % n) * win[k], 0.0);
        }
        fft.forward(buf);
        // A full-scale sine reads 0 dB: the Hann window halves the sum.
        let norm = 4.0 / n as f32;
        let cols = (p.w / 2.0) as usize;
        let mut pts = Vec::with_capacity(cols);
        for k in 0..cols {
            let f0 = F_LO * (F_HI / F_LO).powf(k as f32 / cols as f32);
            let f1 = F_LO * (F_HI / F_LO).powf((k + 1) as f32 / cols as f32);
            let b0 = ((f0 / sr * n as f32) as usize).clamp(1, n / 2 - 1);
            let b1 = ((f1 / sr * n as f32) as usize).clamp(b0, n / 2 - 1);
            let mut m = 0.0f32;
            for b in &buf[b0..=b1] {
                m = m.max(b.norm_sqr());
            }
            let db = 10.0 * (m.max(1e-20)).log10() + 20.0 * norm.log10();
            pts.push((p.x + p.w * (k as f32 + 0.5) / cols as f32, dy(&p, db)));
        }
        pts
    });
    let mut fill = pts.clone();
    fill.push((p.right(), p.bottom()));
    fill.push((p.x, p.bottom()));
    c.polygon(&fill, pal.lcd_on, 0.18);
    c.polyline(&pts, pal.lcd_on, 0.9, 1.2);
}

/// The rate the engine runs at (48 kHz before the first block).
fn shared_rate(shared: &Shared) -> f32 {
    let r = slot(shared, scope::RATE);
    if r >= 8000.0 {
        r
    } else {
        48000.0
    }
}

fn draw_vector(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let (cx, cy, rad) = vec_geom(rect);
    let pos = slot(shared, scope::VEC_POS) as usize;
    let n = scope::VEC_PAIRS;
    for k in 0..n {
        let i = (pos + k) % n;
        let l = slot(shared, scope::VEC + 2 * i);
        let r = slot(shared, scope::VEC + 2 * i + 1);
        // Mid up, side across; full scale at the circle.
        let s = (l - r) * std::f32::consts::FRAC_1_SQRT_2;
        let m = (l + r) * std::f32::consts::FRAC_1_SQRT_2;
        let x = cx + (s * rad).clamp(-rad, rad);
        let y = cy - (m * rad).clamp(-rad, rad);
        let a = 0.25 + 0.65 * k as f32 / n as f32;
        c.rect(R::new(x - 0.75, y - 0.75, 1.5, 1.5), pal.lcd_on, a);
    }
    let b = corr_bar(rect);
    let v = slot(shared, scope::CORRELATION).clamp(-1.0, 1.0);
    let x = b.cx() + v * b.w * 0.5;
    let col = if v < 0.0 { pal.warn } else { pal.lcd_on };
    c.rect(
        R::new(
            x.min(b.cx()),
            b.y + 1.0,
            (x - b.cx()).abs().max(1.5),
            b.h - 2.0,
        ),
        col,
        0.85,
    );
    caption(
        c,
        b.right(),
        b.y - 11.0,
        Align::Right,
        pal,
        0.85,
        &format!("CORR {v:+.2}"),
    );
}

fn fmt_lufs(v: f32) -> String {
    if v <= -119.0 {
        "  --.-".into()
    } else {
        format!("{v:6.1}")
    }
}

fn draw_loudness(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let rows = [
        ("MOMENTARY", slot(shared, scope::MOMENTARY), "LUFS"),
        ("SHORT TERM", slot(shared, scope::SHORT), "LUFS"),
        ("INTEGRATED", slot(shared, scope::INTEGRATED), "LUFS"),
        ("TRUE PEAK", slot(shared, scope::TRUE_PEAK), "DBTP"),
    ];
    let x = rect.x + 10.0;
    let mut y = rect.y + 24.0;
    for (name, v, unit) in rows {
        caption(c, x, y, Align::Left, pal, 0.6, name);
        let col = if unit == "DBTP" && v > -1.0 {
            pal.warn
        } else {
            pal.lcd_on
        };
        c.text(
            Face::Mono,
            15.0,
            rect.right() - 40.0,
            y + 9.0,
            Align::Right,
            col,
            0.95,
            &fmt_lufs(v),
        );
        caption(
            c,
            rect.right() - 36.0,
            y + 15.0,
            Align::Left,
            pal,
            0.55,
            unit,
        );
        y += 38.0;
    }
    caption(
        c,
        x,
        rect.bottom() - 14.0,
        Align::Left,
        pal,
        0.5,
        "RESETS WHEN PLAY STARTS",
    );
}
